//! Shared preset JSON and golden wire bytes for `midi-core` / `midi-engine` tests.

use crate::{process_event, EnginePreset, MidiEvent, ProcessorChain};

pub const KEYS_TO_CH3_JSON: &str = include_str!("../../../presets/example.json");

pub const THRU_JSON: &str = r#"{
    "name": "thru",
    "ports": { "input": "in", "output": "out" }
}"#;

pub const REMAP_CH0_TO_CH2_JSON: &str = r#"{
    "name": "remap-ch0",
    "ports": { "input": "in", "output": "out" },
    "channel_map": {
        "mode": "remap",
        "map": [2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]
    },
    "velocity": { "mode": "pass_through" }
}"#;

pub const FANOUT_CH0_JSON: &str = r#"{
    "name": "fanout-ch0",
    "ports": { "input": "in", "output": "out" },
    "channel_map": {
        "mode": "fanout",
        "bits": [96,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]
    },
    "velocity": { "mode": "pass_through" }
}"#;

pub struct GoldenThru {
    pub label: &'static str,
    pub preset_json: &'static str,
    pub input: &'static [u8],
    pub outputs: &'static [&'static [u8]],
}

pub const GOLDEN_THRU: &[GoldenThru] = &[
    GoldenThru {
        label: "keys_to_ch3_note_always_full",
        preset_json: KEYS_TO_CH3_JSON,
        input: &[0x90, 60, 40],
        outputs: &[&[0x92, 60, 127]],
    },
    GoldenThru {
        label: "keys_to_ch3_cc_remap",
        preset_json: KEYS_TO_CH3_JSON,
        input: &[0xb0, 1, 90],
        outputs: &[&[0xb2, 11, 90]],
    },
    GoldenThru {
        label: "thru_identity_note",
        preset_json: THRU_JSON,
        input: &[0x91, 48, 64],
        outputs: &[&[0x91, 48, 64]],
    },
    GoldenThru {
        label: "remap_ch0_note",
        preset_json: REMAP_CH0_TO_CH2_JSON,
        input: &[0x90, 10, 80],
        outputs: &[&[0x92, 10, 80]],
    },
    GoldenThru {
        label: "fanout_ch0_note",
        preset_json: FANOUT_CH0_JSON,
        input: &[0x90, 60, 80],
        outputs: &[&[0x95, 60, 80], &[0x96, 60, 80]],
    },
];

pub fn chain_from_json(json: &str) -> ProcessorChain {
    let preset = EnginePreset::from_json(json).expect("fixture JSON");
    preset.validate().expect("fixture validate");
    preset.to_chain()
}

pub fn transform_wire(chain: &ProcessorChain, message: &[u8]) -> Vec<Vec<u8>> {
    let Some(ev) = MidiEvent::parse(message) else {
        return Vec::new();
    };
    let produced = process_event(chain, ev);
    let mut buf = [0u8; 3];
    produced
        .iter()
        .map(|ev| {
            let n = ev.encode(&mut buf);
            buf[..n].to_vec()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChannelMapMode;

    #[test]
    fn fixture_presets_parse() {
        for json in [KEYS_TO_CH3_JSON, THRU_JSON, REMAP_CH0_TO_CH2_JSON, FANOUT_CH0_JSON] {
            let _ = chain_from_json(json);
        }
    }

    #[test]
    fn golden_thru_bytes() {
        for case in GOLDEN_THRU {
            let chain = chain_from_json(case.preset_json);
            let got = transform_wire(&chain, case.input);
            let got_slices: Vec<&[u8]> = got.iter().map(|v| v.as_slice()).collect();
            assert_eq!(got_slices.as_slice(), case.outputs, "golden mismatch: {}", case.label);
        }
    }

    #[test]
    fn channel_map_modes_from_fixtures() {
        let keys = EnginePreset::from_json(KEYS_TO_CH3_JSON).unwrap();
        assert!(matches!(keys.channel_map, ChannelMapMode::AllTo { channel: 2 }));
        let thru = EnginePreset::from_json(THRU_JSON).unwrap();
        assert!(matches!(thru.channel_map, ChannelMapMode::Identity));
        let remap = EnginePreset::from_json(REMAP_CH0_TO_CH2_JSON).unwrap();
        assert_eq!(remap.channel_map.map_channel(0), 2);
        let fanout = EnginePreset::from_json(FANOUT_CH0_JSON).unwrap();
        assert_eq!(fanout.channel_map.dest_mask(0), (1 << 5) | (1 << 6));
    }
}
