//! JSON-loadable engine preset (config side; not on the RT hot path).

use serde::{Deserialize, Serialize};

use crate::process::{ProcessorChain, MAX_CC_MAP};
use crate::route::{RouteConfig, MAX_ROUTES};
use crate::zone::{ZoneConfig, MAX_ZONES};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortsConfig {
    /// Substring match against the MIDI input port name.
    pub input: String,
    /// Substring match against the MIDI output port name.
    pub output: String,
}

/// How input channels are rewritten on the thru path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ChannelMapMode {
    /// Leave channels unchanged.
    Identity,
    /// Force every channel voice message onto one output channel (0–15).
    AllTo { channel: u8 },
    /// Per-input-channel remap table (length 16). Index = in channel.
    Remap { map: [u8; 16] },
    /// Per-input bitmask of destinations. `bits[in] == 0` means identity
    /// (that channel passes through unchanged). Bit `j` of `bits[i]` maps
    /// incoming channel `i` onto outgoing channel `j`.
    Fanout { bits: [u16; 16] },
}

impl Default for ChannelMapMode {
    fn default() -> Self {
        Self::Identity
    }
}

/// Destination mask for one input channel. `0` means pass through `in_channel`.
#[inline]
pub fn fanout_dest_mask(bits: u16, in_channel: u8) -> u16 {
    if bits == 0 {
        1u16 << (in_channel & 0x0f)
    } else {
        bits
    }
}

/// True when this input has no remap (pass through itself only).
#[inline]
pub fn fanout_is_identity(bits: u16, in_channel: u8) -> bool {
    bits == 0 || bits == (1u16 << (in_channel & 0x0f))
}

/// Toggle an output destination. Empty / self-only collapses back to identity (`0`).
/// The first tap away from identity replaces pass-through with that destination
/// (ch 1 → ch 6), instead of keeping the original channel in the set.
pub fn toggle_fanout_bit(bits: u16, in_channel: u8, out_channel: u8) -> u16 {
    let in_channel = in_channel & 0x0f;
    let out_channel = out_channel & 0x0f;
    if bits == 0 {
        if out_channel == in_channel {
            return 0;
        }
        return 1u16 << out_channel;
    }
    let mut mask = bits;
    mask ^= 1u16 << out_channel;
    if fanout_is_identity(mask, in_channel) {
        0
    } else {
        mask
    }
}

/// Compact 1-based target list for the input grid subtitle (`"6"` / `"6 7"`).
/// `None` when the channel is identity (no remap).
pub fn format_fanout_targets(bits: u16, in_channel: u8) -> Option<String> {
    if fanout_is_identity(bits, in_channel) {
        return None;
    }
    let mut parts = Vec::new();
    for j in 0..16u8 {
        if bits & (1 << j) != 0 {
            parts.push((j + 1).to_string());
        }
    }
    if parts.len() > 4 {
        Some(format!("{},+{}", parts[..3].join(","), parts.len() - 3))
    } else {
        Some(parts.join(","))
    }
}

impl ChannelMapMode {
    /// First destination (1:1 callers). Fan-out uses [`Self::dest_mask`].
    #[inline]
    pub fn map_channel(&self, in_channel: u8) -> u8 {
        let mask = self.dest_mask(in_channel);
        mask.trailing_zeros() as u8
    }

    /// Bitmask of output channels (0–15) for one incoming channel.
    #[inline]
    pub fn dest_mask(&self, in_channel: u8) -> u16 {
        let in_channel = in_channel & 0x0f;
        match self {
            Self::Identity => 1u16 << in_channel,
            Self::AllTo { channel } => 1u16 << (*channel & 0x0f),
            Self::Remap { map } => 1u16 << (map[in_channel as usize] & 0x0f),
            Self::Fanout { bits } => fanout_dest_mask(bits[in_channel as usize], in_channel),
        }
    }
}

fn default_cc_max() -> u8 {
    127
}

/// One CC rewrite rule: `(in_ch, in_cc) → (out_ch, out_cc)` with optional value scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcMapEntry {
    pub in_channel: u8,
    pub in_cc: u8,
    pub out_channel: u8,
    pub out_cc: u8,
    #[serde(default)]
    pub in_min: u8,
    #[serde(default = "default_cc_max")]
    pub in_max: u8,
    #[serde(default)]
    pub out_min: u8,
    #[serde(default = "default_cc_max")]
    pub out_max: u8,
    #[serde(default)]
    pub invert: bool,
}

impl CcMapEntry {
    pub fn identity_number(in_channel: u8, in_cc: u8) -> Self {
        Self {
            in_channel: in_channel & 0x0f,
            in_cc: in_cc & 0x7f,
            out_channel: in_channel & 0x0f,
            out_cc: in_cc & 0x7f,
            in_min: 0,
            in_max: 127,
            out_min: 0,
            out_max: 127,
            invert: false,
        }
    }

    /// Linear map of `value` through in/out ranges, with optional invert, clamp 0–127.
    pub fn map_value(self, value: u8) -> u8 {
        let v = value.min(127);
        let in_lo = self.in_min.min(self.in_max).min(127);
        let in_hi = self.in_min.max(self.in_max).min(127);
        let out_lo = self.out_min.min(self.out_max).min(127);
        let out_hi = self.out_min.max(self.out_max).min(127);
        let clamped = v.clamp(in_lo, in_hi);
        let mapped = if in_hi == in_lo {
            out_lo
        } else {
            let t = (clamped as u16 - in_lo as u16) as f32 / (in_hi - in_lo) as f32;
            let t = if self.invert { 1.0 - t } else { t };
            (out_lo as f32 + t * (out_hi - out_lo) as f32).round() as u8
        };
        mapped.min(127)
    }
}

fn default_true() -> bool {
    true
}

fn default_all_channels() -> u16 {
    0xffff
}

/// Include/exclude MIDI by voice type and channel (plus raw clock/SysEx flags).
///
/// Default passes everything. Applied before channel/CC/velocity transforms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageFilter {
    #[serde(default = "default_true")]
    pub notes: bool,
    #[serde(default = "default_true")]
    pub control_change: bool,
    #[serde(default = "default_true")]
    pub program_change: bool,
    #[serde(default = "default_true")]
    pub pressure: bool,
    #[serde(default = "default_true")]
    pub pitch_bend: bool,
    /// MIDI clock / start / continue / stop / active sensing (status ≥ 0xF8 or F2/F3).
    #[serde(default = "default_true")]
    pub clock_transport: bool,
    #[serde(default = "default_true")]
    pub sysex: bool,
    /// Bit `i` allows wire channel `i` (0–15). Default all channels.
    #[serde(default = "default_all_channels")]
    pub channel_mask: u16,
}

impl Default for MessageFilter {
    fn default() -> Self {
        Self {
            notes: true,
            control_change: true,
            program_change: true,
            pressure: true,
            pitch_bend: true,
            clock_transport: true,
            sysex: true,
            channel_mask: 0xffff,
        }
    }
}

impl MessageFilter {
    #[inline]
    pub fn allows_channel(&self, channel: u8) -> bool {
        self.channel_mask & (1u16 << (channel & 0x0f)) != 0
    }

    #[inline]
    pub fn toggle_channel(&mut self, channel: u8) {
        self.channel_mask ^= 1u16 << (channel & 0x0f);
    }

    /// Whether a parsed channel-voice event should continue through the chain.
    pub fn allows_event(&self, event: crate::event::MidiEvent) -> bool {
        if !self.allows_channel(event.channel()) {
            return false;
        }
        use crate::event::MidiEvent::*;
        match event {
            NoteOn { .. } | NoteOff { .. } => self.notes,
            ControlChange { .. } => self.control_change,
            ProgramChange { .. } => self.program_change,
            PolyPressure { .. } | ChannelPressure { .. } => self.pressure,
            PitchBend { .. } => self.pitch_bend,
        }
    }

    /// Whether unparsed SysEx / realtime / system-common bytes should forward.
    pub fn allows_raw(&self, bytes: &[u8]) -> bool {
        let Some(&status) = bytes.first() else {
            return false;
        };
        if status == 0xf0 || status == 0xf7 {
            return self.sysex;
        }
        // System common + realtime used for clock/transport.
        if status >= 0xf1 {
            return self.clock_transport;
        }
        true
    }
}

/// Velocity transform applied to note-on only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum VelocityConfig {
    PassThrough,
    AlwaysFull,
    Clamp { floor: u8, ceiling: u8 },
    /// Index = input velocity → output velocity (must be length 128).
    Curve { table: Vec<u8> },
}

impl Default for VelocityConfig {
    fn default() -> Self {
        Self::PassThrough
    }
}

impl VelocityConfig {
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
            Self::Curve { table } => table.get(v as usize).copied().unwrap_or(v) & 0x7f,
        }
    }

    /// Soft feel: quiet hits stay quieter (x² / 127).
    pub fn soft_curve() -> Self {
        let mut table = vec![0u8; 128];
        for i in 1..128u16 {
            table[i as usize] = ((i * i) / 127) as u8;
        }
        Self::Curve { table }
    }

    /// Hard feel: quiet hits jump up (√(x/127)×127).
    pub fn hard_curve() -> Self {
        let mut table = vec![0u8; 128];
        for i in 1..128u16 {
            let t = (i as f32 / 127.0).sqrt() * 127.0;
            table[i as usize] = t.round().clamp(0.0, 127.0) as u8;
        }
        Self::Curve { table }
    }

    pub fn default_clamp() -> Self {
        Self::Clamp {
            floor: 40,
            ceiling: 110,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnginePreset {
    pub name: String,
    pub ports: PortsConfig,
    /// USB port routing matrix. Empty = synthesize one route from [`Self::ports`].
    #[serde(default)]
    pub routes: Vec<RouteConfig>,
    #[serde(default)]
    pub channel_map: ChannelMapMode,
    #[serde(default)]
    pub message_filter: MessageFilter,
    /// Semitone transpose (−24…+24). Applied to note-on/off and poly pressure.
    #[serde(default)]
    pub transpose_semitones: i8,
    /// When true (default), skip GM drum channel 10 (index 9).
    #[serde(default = "default_true")]
    pub transpose_skip_drums: bool,
    /// Keyboard zones (first match wins). Empty = no zone split.
    #[serde(default)]
    pub zones: Vec<ZoneConfig>,
    #[serde(default)]
    pub cc_map: Vec<CcMapEntry>,
    #[serde(default)]
    pub velocity: VelocityConfig,
}

impl EnginePreset {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    pub fn from_path(path: impl AsRef<std::path::Path>) -> Result<Self, PresetError> {
        let text = std::fs::read_to_string(path.as_ref())?;
        let preset = Self::from_json(&text)?;
        preset.validate()?;
        Ok(preset)
    }

    /// Routes used at runtime: explicit table, else one route from `ports`.
    pub fn effective_routes(&self) -> Vec<RouteConfig> {
        if self.routes.is_empty() {
            vec![RouteConfig::from_ports(&self.ports)]
        } else {
            self.routes.iter().take(MAX_ROUTES).cloned().collect()
        }
    }

    /// Soft validation for channels / CC ranges / curve length.
    pub fn validate(&self) -> Result<(), PresetError> {
        if self.routes.is_empty()
            && (self.ports.input.trim().is_empty() || self.ports.output.trim().is_empty())
        {
            return Err(PresetError::Invalid(
                "ports.input and ports.output must be non-empty when routes is empty".into(),
            ));
        }
        if self.routes.len() > MAX_ROUTES {
            return Err(PresetError::Invalid(format!(
                "routes has {} entries; max is {MAX_ROUTES}",
                self.routes.len()
            )));
        }
        for (i, route) in self.routes.iter().enumerate() {
            if route.enabled && route.destination_needles().next().is_none() {
                return Err(PresetError::Invalid(format!(
                    "routes[{i}] is enabled but has no destinations"
                )));
            }
        }
        match &self.channel_map {
            ChannelMapMode::AllTo { channel } if *channel > 15 => {
                return Err(PresetError::Invalid(
                    "channel_map all_to.channel must be 0–15".into(),
                ));
            }
            ChannelMapMode::Remap { map } => {
                for (i, ch) in map.iter().enumerate() {
                    if *ch > 15 {
                        return Err(PresetError::Invalid(format!(
                            "channel_map.remap[{i}] must be 0–15"
                        )));
                    }
                }
            }
            ChannelMapMode::Fanout { .. } => {}
            _ => {}
        }
        if self.transpose_semitones < -24 || self.transpose_semitones > 24 {
            return Err(PresetError::Invalid(
                "transpose_semitones must be in −24…+24".into(),
            ));
        }
        if self.zones.len() > MAX_ZONES {
            return Err(PresetError::Invalid(format!(
                "zones has {} entries; max is {MAX_ZONES}",
                self.zones.len()
            )));
        }
        for (i, z) in self.zones.iter().enumerate() {
            if z.dest_channel > 15 || z.low > 127 || z.high > 127 {
                return Err(PresetError::Invalid(format!(
                    "zones[{i}] out of range (note 0–127, ch 0–15)"
                )));
            }
            if z.transpose < -24 || z.transpose > 24 {
                return Err(PresetError::Invalid(format!(
                    "zones[{i}].transpose must be in −24…+24"
                )));
            }
        }
        if self.cc_map.len() > MAX_CC_MAP {
            return Err(PresetError::Invalid(format!(
                "cc_map has {} entries; max is {MAX_CC_MAP}",
                self.cc_map.len()
            )));
        }
        for (i, e) in self.cc_map.iter().enumerate() {
            if e.in_channel > 15 || e.out_channel > 15 || e.in_cc > 127 || e.out_cc > 127 {
                return Err(PresetError::Invalid(format!(
                    "cc_map[{i}] out of range (ch 0–15, cc 0–127)"
                )));
            }
        }
        if let VelocityConfig::Clamp { floor, ceiling } = &self.velocity {
            if *floor > 127 || *ceiling > 127 || floor > ceiling {
                return Err(PresetError::Invalid(
                    "velocity clamp: floor/ceiling must be 0–127 and floor <= ceiling".into(),
                ));
            }
        }
        if let VelocityConfig::Curve { table } = &self.velocity {
            if table.len() != 128 {
                return Err(PresetError::Invalid(format!(
                    "velocity curve table must have 128 entries, got {}",
                    table.len()
                )));
            }
        }
        Ok(())
    }

    /// Build the hot-path processor chain from this preset.
    pub fn to_chain(&self) -> ProcessorChain {
        ProcessorChain::from_preset(self)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PresetError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid preset: {0}")]
    Invalid(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_example_shape() {
        let json = r#"{
            "name": "keys-to-ch3",
            "ports": { "input": "Controller", "output": "Synth" },
            "channel_map": { "mode": "all_to", "channel": 2 },
            "cc_map": [
                { "in_channel": 0, "in_cc": 1, "out_channel": 2, "out_cc": 11 }
            ],
            "velocity": { "mode": "always_full" }
        }"#;
        let p = EnginePreset::from_json(json).unwrap();
        p.validate().unwrap();
        assert_eq!(p.name, "keys-to-ch3");
        assert_eq!(p.channel_map.map_channel(0), 2);
        assert_eq!(p.velocity.map(40), 127);
    }

    #[test]
    fn identity_defaults() {
        let json = r#"{
            "name": "thru",
            "ports": { "input": "in", "output": "out" }
        }"#;
        let p = EnginePreset::from_json(json).unwrap();
        assert!(matches!(p.channel_map, ChannelMapMode::Identity));
        assert!(p.cc_map.is_empty());
        assert!(matches!(p.velocity, VelocityConfig::PassThrough));
    }

    #[test]
    fn reject_bad_channel() {
        let json = r#"{
            "name": "bad",
            "ports": { "input": "in", "output": "out" },
            "channel_map": { "mode": "all_to", "channel": 16 }
        }"#;
        let p = EnginePreset::from_json(json).unwrap();
        assert!(p.validate().is_err());
    }

    #[test]
    fn effective_routes_from_ports_when_empty() {
        let p = EnginePreset {
            name: "thru".into(),
            ports: PortsConfig {
                input: "MPK".into(),
                output: "U2MIDI".into(),
            },
            routes: Vec::new(),
            channel_map: ChannelMapMode::Identity,
            message_filter: MessageFilter::default(),
            transpose_semitones: 0,
            transpose_skip_drums: true,
            zones: Vec::new(),
            cc_map: vec![],
            velocity: VelocityConfig::PassThrough,
        };
        let routes = p.effective_routes();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].sources, vec!["MPK"]);
        assert_eq!(routes[0].destinations, vec!["U2MIDI"]);
    }

    #[test]
    fn routes_override_ports_pair() {
        let json = r#"{
            "name": "matrix",
            "ports": { "input": "legacy-in", "output": "legacy-out" },
            "routes": [
                { "sources": ["A"], "destinations": ["X"] },
                { "sources": ["B"], "destinations": ["Y", "Z"], "enabled": true }
            ]
        }"#;
        let p = EnginePreset::from_json(json).unwrap();
        p.validate().unwrap();
        assert_eq!(p.effective_routes().len(), 2);
        assert_eq!(p.routes[1].destinations, vec!["Y", "Z"]);
    }

    #[test]
    fn fanout_mask_and_subtitle() {
        let mut bits = [0u16; 16];
        bits[0] = 1 << 5;
        let mode = ChannelMapMode::Fanout { bits };
        assert_eq!(mode.map_channel(0), 5);
        assert_eq!(mode.dest_mask(0), 1 << 5);
        assert_eq!(mode.dest_mask(1), 1 << 1);
        assert_eq!(format_fanout_targets(bits[0], 0).as_deref(), Some("6"));
        assert_eq!(format_fanout_targets(0, 0), None);
        assert_eq!(toggle_fanout_bit(0, 0, 5), 1 << 5);
        bits[0] = toggle_fanout_bit(bits[0], 0, 6);
        assert_eq!(format_fanout_targets(bits[0], 0).as_deref(), Some("6,7"));
        bits[0] = toggle_fanout_bit(bits[0], 0, 5);
        bits[0] = toggle_fanout_bit(bits[0], 0, 6);
        assert_eq!(bits[0], 0);
    }
}
