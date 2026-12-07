//! Clipper-format engines ported to PiDI (GPL-3.0-only sections keep Clipper headers).

mod lofi;
mod synth;

pub use synth::{
    bench_lofi, pack_clipper_param, unpack_clipper_param, ClipperEngineId, ClipperSynth,
    CLIPPER_PARAM_COUNT, MAX_CLIPPER_VOICES,
};