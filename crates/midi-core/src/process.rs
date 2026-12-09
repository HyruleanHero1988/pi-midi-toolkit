//! Ordered Phase-1 transform chain (channel → CC → velocity).
//!
//! Built once from a preset; after that, [`process_event`] does no heap allocation.

use crate::event::MidiEvent;
use crate::preset::{CcMapEntry, ChannelMapMode, EnginePreset, MessageFilter, VelocityConfig};
use crate::transpose::TransposeState;
use crate::zone::ZoneState;

/// Max events one input can expand into (one per MIDI channel on fan-out).
pub const MAX_OUT: usize = 16;
/// Max CC remap rules stored in the hot-path chain (overflow truncated with a warning at load).
pub const MAX_CC_MAP: usize = 64;

/// Stack-allocated output from [`process_event`] — no heap on the hot path.
#[derive(Debug, Clone)]
pub struct ProcessOutput {
    events: [MidiEvent; MAX_OUT],
    len: usize,
}

impl ProcessOutput {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            events: [MidiEvent::ChannelPressure {
                channel: 0,
                pressure: 0,
            }; MAX_OUT],
            len: 0,
        }
    }

    #[inline]
    pub fn one(event: MidiEvent) -> Self {
        let mut out = Self::empty();
        out.push(event);
        out
    }

    #[inline]
    pub fn push(&mut self, event: MidiEvent) {
        if self.len < MAX_OUT {
            self.events[self.len] = event;
            self.len += 1;
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn as_slice(&self) -> &[MidiEvent] {
        &self.events[..self.len]
    }

    pub fn iter(&self) -> impl Iterator<Item = MidiEvent> + '_ {
        self.as_slice().iter().copied()
    }
}

/// Hot-path velocity transform (curve stored inline, no `Vec` indirection).
#[derive(Debug, Clone)]
pub enum VelocityRuntime {
    PassThrough,
    AlwaysFull,
    Clamp { floor: u8, ceiling: u8 },
    Curve([u8; 128]),
}

impl VelocityRuntime {
    pub fn from_config(cfg: &VelocityConfig) -> Self {
        match cfg {
            VelocityConfig::PassThrough => Self::PassThrough,
            VelocityConfig::AlwaysFull => Self::AlwaysFull,
            VelocityConfig::Clamp { floor, ceiling } => Self::Clamp {
                floor: *floor,
                ceiling: *ceiling,
            },
            VelocityConfig::Curve { table } => {
                let mut curve = [0u8; 128];
                for (i, slot) in curve.iter_mut().enumerate() {
                    *slot = table.get(i).copied().unwrap_or(i as u8) & 0x7f;
                }
                Self::Curve(curve)
            }
        }
    }

    #[inline]
    pub fn map(&self, velocity: u8) -> u8 {
        let v = velocity.min(127);
        match self {
            Self::PassThrough => v,
            Self::AlwaysFull => {
                if v == 0 {
                    0
                } else {
                    127
                }
            }
            Self::Clamp { floor, ceiling } => {
                if v == 0 {
                    0
                } else {
                    v.clamp(*floor, (*ceiling).min(127))
                }
            }
            Self::Curve(table) => table[v as usize] & 0x7f,
        }
    }
}

/// Fixed processor chain built from a preset (owned copy for RT use).
#[derive(Debug, Clone)]
pub struct ProcessorChain {
    message_filter: MessageFilter,
    transpose_semitones: i8,
    transpose_skip_drums: bool,
    zones: Vec<crate::zone::ZoneConfig>,
    channel_map: ChannelMapMode,
    cc_map: [CcMapEntry; MAX_CC_MAP],
    cc_len: usize,
    velocity: VelocityRuntime,
}

impl ProcessorChain {
    pub fn from_preset(preset: &EnginePreset) -> Self {
        let mut cc_map = [CcMapEntry::identity_number(0, 0); MAX_CC_MAP];
        let n = preset.cc_map.len().min(MAX_CC_MAP);
        cc_map[..n].clone_from_slice(&preset.cc_map[..n]);
        Self {
            message_filter: preset.message_filter.clone(),
            transpose_semitones: preset.transpose_semitones.clamp(-24, 24),
            transpose_skip_drums: preset.transpose_skip_drums,
            zones: preset
                .zones
                .iter()
                .take(crate::zone::MAX_ZONES)
                .cloned()
                .collect(),
            channel_map: preset.channel_map.clone(),
            cc_map,
            cc_len: n,
            velocity: VelocityRuntime::from_config(&preset.velocity),
        }
    }

    pub fn identity() -> Self {
        Self {
            message_filter: MessageFilter::default(),
            transpose_semitones: 0,
            transpose_skip_drums: true,
            zones: Vec::new(),
            channel_map: ChannelMapMode::Identity,
            cc_map: [CcMapEntry::identity_number(0, 0); MAX_CC_MAP],
            cc_len: 0,
            velocity: VelocityRuntime::PassThrough,
        }
    }

    #[inline]
    pub fn message_filter(&self) -> &MessageFilter {
        &self.message_filter
    }

    #[inline]
    pub fn transpose_semitones(&self) -> i8 {
        self.transpose_semitones
    }

    #[inline]
    pub fn transpose_skip_drums(&self) -> bool {
        self.transpose_skip_drums
    }

    #[inline]
    pub fn zones(&self) -> &[crate::zone::ZoneConfig] {
        &self.zones
    }

    #[inline]
    pub fn channel_map(&self) -> &ChannelMapMode {
        &self.channel_map
    }

    #[inline]
    pub fn velocity(&self) -> &VelocityRuntime {
        &self.velocity
    }

    #[inline]
    pub fn cc_map(&self) -> &[CcMapEntry] {
        &self.cc_map[..self.cc_len]
    }
}

/// Apply message filter → channel remap → CC remap → velocity.
///
/// Transpose is not applied here — use [`process_event_with_transpose`] with a
/// sticky [`TransposeState`] so note-offs stay paired across offset changes.
pub fn process_event(chain: &ProcessorChain, event: MidiEvent) -> ProcessOutput {
    process_filtered_mapped(chain, event)
}

/// Like [`process_event`], but applies sticky semitone transpose after the filter.
pub fn process_event_with_transpose(
    chain: &ProcessorChain,
    event: MidiEvent,
    transpose: &mut TransposeState,
) -> ProcessOutput {
    let mut zones = ZoneState::new();
    process_event_full(chain, event, transpose, &mut zones)
}

/// Filter → zones → transpose → channel/CC/velocity.
pub fn process_event_full(
    chain: &ProcessorChain,
    event: MidiEvent,
    transpose: &mut TransposeState,
    zones: &mut ZoneState,
) -> ProcessOutput {
    if !chain.message_filter.allows_event(event) {
        return ProcessOutput::empty();
    }
    let Some(event) = zones.map_event(chain.zones(), event) else {
        return ProcessOutput::empty();
    };
    let event = transpose.map_event(
        chain.transpose_semitones,
        chain.transpose_skip_drums,
        event,
    );
    process_mapped(chain, event)
}

fn process_filtered_mapped(chain: &ProcessorChain, event: MidiEvent) -> ProcessOutput {
    if !chain.message_filter.allows_event(event) {
        return ProcessOutput::empty();
    }
    process_mapped(chain, event)
}

fn process_mapped(chain: &ProcessorChain, event: MidiEvent) -> ProcessOutput {
    let mut out = ProcessOutput::empty();
    match event {
        MidiEvent::ControlChange {
            channel,
            controller,
            value,
        } => {
            if let Some(mapped) = lookup_cc(chain.cc_map(), channel, controller) {
                out.push(MidiEvent::ControlChange {
                    channel: mapped.out_channel & 0x0f,
                    controller: mapped.out_cc & 0x7f,
                    value: mapped.map_value(value),
                });
            } else {
                push_mapped_channel_events(&mut out, chain, event);
            }
        }
        other => push_mapped_channel_events(&mut out, chain, other),
    }
    out
}

fn push_mapped_channel_events(
    out: &mut ProcessOutput,
    chain: &ProcessorChain,
    event: MidiEvent,
) {
    let mask = chain.channel_map.dest_mask(event.channel());
    for dest in 0..16u8 {
        if mask & (1 << dest) == 0 {
            continue;
        }
        let mapped = event.with_channel(dest);
        out.push(match mapped {
            MidiEvent::NoteOn {
                channel,
                note,
                velocity,
            } => MidiEvent::NoteOn {
                channel,
                note,
                velocity: chain.velocity.map(velocity),
            },
            e => e,
        });
    }
}

pub fn lookup_cc(map: &[CcMapEntry], channel: u8, controller: u8) -> Option<&CcMapEntry> {
    let channel = channel & 0x0f;
    let controller = controller & 0x7f;
    map.iter()
        .find(|e| (e.in_channel & 0x0f) == channel && (e.in_cc & 0x7f) == controller)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::{CcMapEntry, ChannelMapMode, PortsConfig, VelocityConfig};

    fn chain(
        channel_map: ChannelMapMode,
        cc_map: Vec<CcMapEntry>,
        velocity: VelocityConfig,
    ) -> ProcessorChain {
        ProcessorChain::from_preset(&EnginePreset {
            name: "test".into(),
            ports: PortsConfig {
                input: "in".into(),
                output: "out".into(),
            },
            routes: Vec::new(),
            channel_map,
            message_filter: MessageFilter::default(),
            transpose_semitones: 0,
            transpose_skip_drums: true,
            zones: Vec::new(),
            cc_map,
            velocity,
        })
    }

    #[test]
    fn channel_all_to() {
        let c = chain(
            ChannelMapMode::AllTo { channel: 2 },
            vec![],
            VelocityConfig::PassThrough,
        );
        let out = process_event(
            &c,
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 80,
            },
        );
        assert_eq!(
            out.as_slice(),
            &[MidiEvent::NoteOn {
                channel: 2,
                note: 60,
                velocity: 80,
            }]
        );
    }

    #[test]
    fn channel_remap_table() {
        let mut map = [0u8; 16];
        map[0] = 2;
        map[1] = 3;
        let c = chain(
            ChannelMapMode::Remap { map },
            vec![],
            VelocityConfig::PassThrough,
        );
        assert_eq!(
            process_event(
                &c,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: 10,
                    velocity: 1,
                }
            )
            .as_slice()[0]
            .channel(),
            2
        );
        assert_eq!(
            process_event(
                &c,
                MidiEvent::NoteOn {
                    channel: 1,
                    note: 10,
                    velocity: 1,
                }
            )
            .as_slice()[0]
            .channel(),
            3
        );
    }

    #[test]
    fn always_full_velocity() {
        let c = chain(
            ChannelMapMode::Identity,
            vec![],
            VelocityConfig::AlwaysFull,
        );
        let out = process_event(
            &c,
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 40,
            },
        );
        assert_eq!(
            out.as_slice()[0],
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 127,
            }
        );
        let off = process_event(
            &c,
            MidiEvent::NoteOff {
                channel: 0,
                note: 60,
                velocity: 64,
            },
        );
        assert_eq!(
            off.as_slice()[0],
            MidiEvent::NoteOff {
                channel: 0,
                note: 60,
                velocity: 64,
            }
        );
    }

    #[test]
    fn velocity_curve_runtime() {
        let mut table = vec![0u8; 128];
        table[40] = 90;
        let c = chain(
            ChannelMapMode::Identity,
            vec![],
            VelocityConfig::Curve { table },
        );
        assert_eq!(
            process_event(
                &c,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: 1,
                    velocity: 40,
                }
            )
            .as_slice()[0],
            MidiEvent::NoteOn {
                channel: 0,
                note: 1,
                velocity: 90,
            }
        );
    }

    #[test]
    fn cc_remap_overrides_channel_map() {
        let mut entry = CcMapEntry::identity_number(0, 1);
        entry.out_channel = 2;
        entry.out_cc = 11;
        let c = chain(
            ChannelMapMode::AllTo { channel: 5 },
            vec![entry],
            VelocityConfig::PassThrough,
        );
        let out = process_event(
            &c,
            MidiEvent::ControlChange {
                channel: 0,
                controller: 1,
                value: 90,
            },
        );
        assert_eq!(
            out.as_slice()[0],
            MidiEvent::ControlChange {
                channel: 2,
                controller: 11,
                value: 90,
            }
        );
    }

    #[test]
    fn cc_rescale_and_invert() {
        let mut entry = CcMapEntry::identity_number(0, 1);
        entry.out_min = 20;
        entry.out_max = 100;
        assert_eq!(entry.map_value(0), 20);
        assert_eq!(entry.map_value(127), 100);
        entry.invert = true;
        assert_eq!(entry.map_value(0), 100);
        assert_eq!(entry.map_value(127), 20);
        entry.invert = false;
        entry.in_min = 10;
        entry.in_max = 100;
        assert_eq!(entry.map_value(0), 20); // clamp to in_min then map
        assert_eq!(entry.map_value(200), 100);

        let c = chain(
            ChannelMapMode::Identity,
            vec![entry],
            VelocityConfig::PassThrough,
        );
        let out = process_event(
            &c,
            MidiEvent::ControlChange {
                channel: 0,
                controller: 1,
                value: 10,
            },
        );
        assert_eq!(
            out.as_slice()[0],
            MidiEvent::ControlChange {
                channel: 0,
                controller: 1,
                value: 20,
            }
        );
    }

    #[test]
    fn unmatched_cc_gets_channel_map() {
        let c = chain(
            ChannelMapMode::AllTo { channel: 3 },
            vec![],
            VelocityConfig::PassThrough,
        );
        let out = process_event(
            &c,
            MidiEvent::ControlChange {
                channel: 0,
                controller: 7,
                value: 100,
            },
        );
        assert_eq!(
            out.as_slice()[0],
            MidiEvent::ControlChange {
                channel: 3,
                controller: 7,
                value: 100,
            }
        );
    }

    #[test]
    fn velocity_clamp() {
        let c = chain(
            ChannelMapMode::Identity,
            vec![],
            VelocityConfig::Clamp {
                floor: 40,
                ceiling: 100,
            },
        );
        assert_eq!(
            process_event(
                &c,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: 1,
                    velocity: 10,
                }
            )
            .as_slice()[0],
            MidiEvent::NoteOn {
                channel: 0,
                note: 1,
                velocity: 40,
            }
        );
    }

    #[test]
    fn channel_fanout_emits_each_destination() {
        let mut bits = [0u16; 16];
        bits[0] = (1 << 5) | (1 << 6);
        let c = chain(
            ChannelMapMode::Fanout { bits },
            vec![],
            VelocityConfig::PassThrough,
        );
        let out = process_event(
            &c,
            MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 80,
            },
        );
        assert_eq!(
            out.as_slice(),
            &[
                MidiEvent::NoteOn {
                    channel: 5,
                    note: 60,
                    velocity: 80,
                },
                MidiEvent::NoteOn {
                    channel: 6,
                    note: 60,
                    velocity: 80,
                },
            ]
        );
        let pass = process_event(
            &c,
            MidiEvent::NoteOff {
                channel: 2,
                note: 10,
                velocity: 0,
            },
        );
        assert_eq!(
            pass.as_slice(),
            &[MidiEvent::NoteOff {
                channel: 2,
                note: 10,
                velocity: 0,
            }]
        );
    }

    #[test]
    fn filter_blocks_cc_passes_notes() {
        let mut filter = MessageFilter::default();
        filter.control_change = false;
        let c = ProcessorChain::from_preset(&EnginePreset {
            name: "test".into(),
            ports: PortsConfig {
                input: "in".into(),
                output: "out".into(),
            },
            routes: Vec::new(),
            channel_map: ChannelMapMode::Identity,
            message_filter: filter,
            transpose_semitones: 0,
            transpose_skip_drums: true,
            zones: Vec::new(),
            cc_map: vec![],
            velocity: VelocityConfig::PassThrough,
        });
        assert!(process_event(
            &c,
            MidiEvent::ControlChange {
                channel: 0,
                controller: 1,
                value: 64,
            }
        )
        .is_empty());
        assert_eq!(
            process_event(
                &c,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 80,
                }
            )
            .len(),
            1
        );
    }

    #[test]
    fn filter_channel_mask() {
        let mut filter = MessageFilter::default();
        filter.channel_mask = 0b11; // ch 1–2 only (0 and 1)
        let c = ProcessorChain::from_preset(&EnginePreset {
            name: "test".into(),
            ports: PortsConfig {
                input: "in".into(),
                output: "out".into(),
            },
            routes: Vec::new(),
            channel_map: ChannelMapMode::Identity,
            message_filter: filter,
            transpose_semitones: 0,
            transpose_skip_drums: true,
            zones: Vec::new(),
            cc_map: vec![],
            velocity: VelocityConfig::PassThrough,
        });
        assert_eq!(
            process_event(
                &c,
                MidiEvent::NoteOn {
                    channel: 1,
                    note: 60,
                    velocity: 80,
                }
            )
            .len(),
            1
        );
        assert!(process_event(
            &c,
            MidiEvent::NoteOn {
                channel: 2,
                note: 60,
                velocity: 80,
            }
        )
        .is_empty());
    }

    #[test]
    fn filter_raw_clock_and_sysex() {
        let mut filter = MessageFilter::default();
        filter.clock_transport = false;
        filter.sysex = false;
        assert!(!filter.allows_raw(&[0xf8]));
        assert!(!filter.allows_raw(&[0xfa]));
        assert!(!filter.allows_raw(&[0xf0, 0x00, 0xf7]));
        filter.clock_transport = true;
        assert!(filter.allows_raw(&[0xf8]));
    }

    #[test]
    fn process_event_is_allocation_free_smoke() {
        let c = chain(
            ChannelMapMode::AllTo { channel: 2 },
            {
                let mut e = CcMapEntry::identity_number(0, 1);
                e.out_channel = 2;
                e.out_cc = 11;
                vec![e]
            },
            VelocityConfig::AlwaysFull,
        );
        for i in 0..10_000u32 {
            let _ = process_event(
                &c,
                MidiEvent::NoteOn {
                    channel: 0,
                    note: (i % 128) as u8,
                    velocity: 40,
                },
            );
        }
    }
}
