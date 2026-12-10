//! Faithful Yamaha DX7 voice engine (msfa / Dexed integer core).

mod algo;
pub mod patch;
mod sysex;
mod synth;

pub use algo::{algo_graph, algo_label, Dx7AlgoGraph};
pub use patch::{
    algorithm, feedback, op_base, pack_155_to_128, patch_name, set_patch_name, unpack_128_to_155,
    DX7_FACTORY_COUNT, DX7_OP_COUNT, DX7_PACKED_BYTES, DX7_PATCH_BYTES, OP_COLORS, OP_NAMES,
};
pub use sysex::{decode_voice_sysex, encode_voice_from_155, encode_voice_sysex};
pub use synth::{
    dx7_slider_field, factory_name, pack_dx7_param, unpack_dx7_param, Dx7OpField, Dx7Synth,
    MAX_DX7_VOICES,
};