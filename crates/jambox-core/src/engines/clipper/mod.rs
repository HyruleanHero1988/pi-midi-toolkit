//! Clipper-format engines ported to PiDI (GPL-3.0-only sections keep Clipper headers).

mod acid;
mod analog;
mod digital;
mod drawbar;
mod dsp;
mod fmx;
mod fmx_algo;
mod fmx_patches;
mod fmx_tables;
mod fmx_wave;
mod formant;
mod grain;
mod fm6;
mod hybrid;
mod hybrid_patches;
mod juno;
mod lofi;
mod macro_osc;
mod noise;
mod phase;
mod phys;
mod sample;
mod sample_rom;
mod q15;
mod strings;
mod tables;
mod synth;
mod terrain;
mod terrain_tables;
mod trio;
mod vector;
mod vector_tables;
mod vps;
mod wave;
mod wave_tables;
mod wseq;

#[cfg(test)]
mod golden_vectors;

pub use synth::{
    bench_acid, bench_analog, bench_digital, bench_drawbar, bench_formant, bench_grain, bench_fm6, bench_fmx, bench_hybrid, bench_juno, bench_lofi,
    bench_macro, bench_noise, bench_phase, bench_phys, bench_sample, bench_strings, bench_terrain, bench_trio, bench_vector,
    bench_vps, bench_wave, bench_wseq, pack_clipper_param, unpack_clipper_param, ClipperEngineId,
    ClipperSynth, CLIPPER_PARAM_COUNT, MAX_CLIPPER_VOICES,
};
