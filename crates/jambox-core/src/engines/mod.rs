//! Swappable keys engines: PiDI legacy backends plus Clipper ports.
//!
//! Clipper (GPL-3.0-only, github.com/isod89/clipper-fm1) uses a table of
//! `engine_t` descriptors with eight `P_E0..P_E7` parameters, per-engine voice
//! state in `voice_t::s[]` / `ph[]`, and optional shared per-part arenas on
//! engine switch (`engines.c` / `voice.c`). PiDI mirrors that shape here without
//! changing the DSP inside [`crate::VoicePool`], [`crate::FmSynth`], or
//! [`crate::BrSynth`].

mod catalog;
mod clipper;
mod host;
mod registry;

pub use catalog::{
    clipper_engine_meta, ClipperEngineCatalogEntry, CLIPPER_ACID_PARAM_LABELS,
    CLIPPER_ANALOG_PARAM_LABELS, CLIPPER_DIGITAL_PARAM_LABELS, CLIPPER_ENGINE_COUNT,
    CLIPPER_DRAWBAR_PARAM_LABELS, CLIPPER_FORMANT_PARAM_LABELS, CLIPPER_LOFI_PARAM_LABELS,
    CLIPPER_NOISE_PARAM_LABELS, CLIPPER_PHASE_PARAM_LABELS, CLIPPER_STRINGS_PARAM_LABELS,
    CLIPPER_JUNO_PARAM_LABELS, CLIPPER_MACRO_PARAM_LABELS, CLIPPER_TERRAIN_PARAM_LABELS,
    CLIPPER_TRIO_PARAM_LABELS, CLIPPER_VECTOR_PARAM_LABELS, CLIPPER_VPS_PARAM_LABELS,
    CLIPPER_PHYS_PARAM_LABELS, CLIPPER_SAMPLE_PARAM_LABELS, CLIPPER_GRAIN_PARAM_LABELS, CLIPPER_HYBRID_PARAM_LABELS, CLIPPER_FM6_PARAM_LABELS, CLIPPER_FMX_PARAM_LABELS, CLIPPER_WAVE_PARAM_LABELS, CLIPPER_WSEQ_PARAM_LABELS,
    KEYS_BACKEND_COUNT,
};
pub use clipper::{
    pack_clipper_param, unpack_clipper_param, ClipperEngineId, ClipperSynth, CLIPPER_PARAM_COUNT,
    MAX_CLIPPER_VOICES,
};
pub use host::KeysEngineHost;
pub use registry::{KeysBackend, KeysEngineRegistry};

/// Offline CPU benchmark for Clipper LOFI (no audio device).
pub fn bench_clipper_lofi(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    clipper::bench_lofi(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper NOISE (no audio device).
pub fn bench_clipper_noise(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    clipper::bench_noise(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper ACID (no audio device).
pub fn bench_clipper_acid(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    clipper::bench_acid(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper ANALOG (no audio device).
pub fn bench_clipper_analog(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_analog(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper STRINGS (no audio device).
pub fn bench_clipper_strings(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_strings(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper PHASE (no audio device).
pub fn bench_clipper_phase(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_phase(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper DIGITAL (no audio device).
pub fn bench_clipper_digital(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_digital(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper FORMANT (no audio device).
pub fn bench_clipper_formant(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_formant(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper DRAWBAR (no audio device).
pub fn bench_clipper_drawbar(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_drawbar(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper TRIO (no audio device).
pub fn bench_clipper_trio(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_trio(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper WAVE (no audio device).
pub fn bench_clipper_wave(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_wave(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper JUNO (no audio device).
pub fn bench_clipper_juno(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_juno(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper VPS (no audio device).
pub fn bench_clipper_vps(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_vps(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper TERRAIN (no audio device).
pub fn bench_clipper_terrain(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_terrain(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper MACRO (no audio device).
pub fn bench_clipper_macro(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_macro(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper VECTOR (no audio device).
pub fn bench_clipper_vector(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_vector(sample_rate, block, seconds, voices)
}

pub fn bench_clipper_fmx(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    clipper::bench_fmx(sample_rate, block, seconds, voices)
}

pub fn bench_clipper_fm6(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    clipper::bench_fm6(sample_rate, block, seconds, voices)
}

pub fn bench_clipper_hybrid(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    clipper::bench_hybrid(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper GRAIN (no audio device).
pub fn bench_clipper_grain(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
    clipper::bench_grain(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper SAMPLE (no audio device).
pub fn bench_clipper_sample(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_sample(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper PHYS (no audio device).
pub fn bench_clipper_phys(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_phys(sample_rate, block, seconds, voices)
}

/// Offline CPU benchmark for Clipper WSEQ (no audio device).
pub fn bench_clipper_wseq(
    sample_rate: u32,
    block: usize,
    seconds: f64,
    voices: u8,
) -> BenchReport {
    clipper::bench_wseq(sample_rate, block, seconds, voices)
}

#[derive(Debug, Clone, Copy)]
pub struct BenchReport {
    pub audio_seconds: f64,
    pub wall_seconds: f64,
    pub cpu_percent_one_core: f64,
    pub worst_block_us: f64,
    pub block_us_budget: f64,
}