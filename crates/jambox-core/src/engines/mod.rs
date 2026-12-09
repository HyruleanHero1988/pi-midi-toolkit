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

macro_rules! bench_clipper_pub {
    ($(#[:meta])* $pub_name:ident, $inner:ident) => {
        $(#[])*
        pub fn $pub_name(sample_rate: u32, block: usize, seconds: f64, voices: u8) -> BenchReport {
            clipper::bench_$inner(sample_rate, block, seconds, voices)
        }
    };
}

bench_clipper_pub!(bench_clipper_lofi, lofi);
bench_clipper_pub!(bench_clipper_noise, noise);
bench_clipper_pub!(bench_clipper_acid, acid);
bench_clipper_pub!(bench_clipper_analog, analog);
bench_clipper_pub!(bench_clipper_strings, strings);
bench_clipper_pub!(bench_clipper_phase, phase);
bench_clipper_pub!(bench_clipper_digital, digital);
bench_clipper_pub!(bench_clipper_formant, formant);
bench_clipper_pub!(bench_clipper_drawbar, drawbar);
bench_clipper_pub!(bench_clipper_trio, trio);
bench_clipper_pub!(bench_clipper_wave, wave);
bench_clipper_pub!(bench_clipper_juno, juno);
bench_clipper_pub!(bench_clipper_vps, vps);
bench_clipper_pub!(bench_clipper_terrain, terrain);
bench_clipper_pub!(bench_clipper_macro, r#macro);
bench_clipper_pub!(bench_clipper_vector, vector);
bench_clipper_pub!(bench_clipper_fmx, fmx);
bench_clipper_pub!(bench_clipper_fm6, fm6);
bench_clipper_pub!(bench_clipper_hybrid, hybrid);
bench_clipper_pub!(bench_clipper_grain, grain);
bench_clipper_pub!(bench_clipper_sample, sample);
bench_clipper_pub!(bench_clipper_phys, phys);
bench_clipper_pub!(bench_clipper_wseq, wseq);

#[derive(Debug, Clone, Copy)]
pub struct BenchReport {
    pub audio_seconds: f64,
    pub wall_seconds: f64,
    pub cpu_percent_one_core: f64,
    pub worst_block_us: f64,
    pub block_us_budget: f64,
}