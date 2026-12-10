//! Static metadata for keys backends and Clipper engine ports.

use super::clipper::ClipperEngineId;

pub const KEYS_BACKEND_COUNT: usize = 6;

pub const CLIPPER_LOFI_PARAM_LABELS: [&'static str; 8] =
    ["CHIP", "WAVE", "DUTY", "CRSH", "SWP", "VIB", "ARP", "TONE"];

pub const CLIPPER_NOISE_PARAM_LABELS: [&'static str; 8] =
    ["MODE", "COLR", "FREQ", "RES", "TRK", "DENS", "DRFT", "CRSH"];

pub const CLIPPER_ACID_PARAM_LABELS: [&'static str; 8] =
    ["WAVE", "CUT", "RES", "ENV", "DEC", "ACC", "DIST", "SWP"];

pub const CLIPPER_ANALOG_PARAM_LABELS: [&'static str; 8] =
    ["WAVE", "DTN", "MIX", "NOIS", "CUT", "RES", "DRV", "KTR"];

pub const CLIPPER_STRINGS_PARAM_LABELS: [&'static str; 8] =
    ["16'", "8'", "4'", "ENS", "CUT", "RATE", "SHP", "RES"];

pub const CLIPPER_PHASE_PARAM_LABELS: [&'static str; 8] =
    ["WAVE", "WAVE2", "DCW", "ENV", "DTN", "LINE", "SUB", "-"];

pub const CLIPPER_DIGITAL_PARAM_LABELS: [&'static str; 8] =
    ["ALG", "R2", "R3", "R4", "IDX", "MDEC", "FB", "-"];

pub const CLIPPER_FORMANT_PARAM_LABELS: [&'static str; 8] =
    ["VOWL", "VOWL2", "TALK", "SHIFT", "BUZZ", "BRTH", "Q", "RAND"];

pub const CLIPPER_DRAWBAR_PARAM_LABELS: [&'static str; 8] =
    ["REG", "SUB", "BODY", "TOP", "PERC", "CLICK", "DRV", "ROTR"];

pub const CLIPPER_TRIO_PARAM_LABELS: [&'static str; 8] =
    ["WAVE", "INT2", "INT3", "DTN", "MODE", "CUT", "RES", "PW"];

pub const CLIPPER_WAVE_PARAM_LABELS: [&'static str; 8] =
    ["TABL", "POS", "DTN", "SUB", "CUT", "RES", "DRV", "KTR"];

pub const CLIPPER_JUNO_PARAM_LABELS: [&'static str; 8] =
    ["WAVE", "PW", "SUB", "NOIS", "HPF", "CUT", "RES", "CHOR"];

pub const CLIPPER_VPS_PARAM_LABELS: [&'static str; 8] =
    ["D", "V", "VENV", "OSC2", "CUT", "RES", "DTN", "SUB"];

pub const CLIPPER_TERRAIN_PARAM_LABELS: [&'static str; 8] =
    ["TERR", "RAD", "X", "Y", "ORB", "DRIFT", "CUT", "RES"];

pub const CLIPPER_MACRO_PARAM_LABELS: [&'static str; 8] =
    ["MODL", "HARM", "TIMB", "MRPH", "CUT", "RES", "DEC", "LPG"];

pub const CLIPPER_VECTOR_PARAM_LABELS: [&'static str; 8] =
    ["A", "B", "C", "D", "X", "Y", "MOVE", "CUT"];

pub const CLIPPER_FMX_PARAM_LABELS: [&'static str; 8] =
    ["PTCH", "ALG", "MOD", "FB", "TIME", "DTN", "VEL", "KTRK"];

pub const CLIPPER_FM6_PARAM_LABELS: [&'static str; 8] =
    ["ALG", "FB", "MLVL", "MRAT", "MEG", "VMOD", "DTUN", "PTCH"];

pub const CLIPPER_HYBRID_PARAM_LABELS: [&'static str; 8] =
    ["CUT", "RES", "FENV", "PTCH", "M1", "M2", "M3", "M4"];

pub const CLIPPER_GRAIN_PARAM_LABELS: [&'static str; 8] =
    ["SRC", "POS", "SIZE", "DENS", "PTCH", "SPRD", "RAND", "TONE"];

pub const CLIPPER_SAMPLE_PARAM_LABELS: [&'static str; 8] =
    ["SET", "TUNE", "BITS", "LOOP", "CUT", "-", "DRV", "-"];

pub const CLIPPER_PHYS_PARAM_LABELS: [&'static str; 8] =
    ["MODEL", "STRC", "BRIT", "DAMP", "POS", "ACC", "BOW", "EXC"];

pub const CLIPPER_WSEQ_PARAM_LABELS: [&'static str; 8] =
    ["SEQ", "RATE", "XFADE", "LOOP", "START", "PITCH", "CUT", "RES"];

#[derive(Debug, Clone, Copy)]
pub struct ClipperEngineCatalogEntry {
    pub id: ClipperEngineId,
    /// Clipper `ENGINES[]` index (editor protocol number).
    pub clipper_index: u8,
    pub name: &'static str,
    pub ported: bool,
    /// Rough port effort for follow-up tickets (not calendar time).
    pub effort_note: &'static str,
}

/// All 23 Clipper synth engines (Clipper 1.2+ `CLIPPER_SYNTH` table).
pub const CLIPPER_ENGINE_CATALOG: [ClipperEngineCatalogEntry; 23] = [
    entry(ClipperEngineId::Analog, 0, "ANALOG", "Done"),
    entry(ClipperEngineId::Digital, 1, "DIGITAL", "Done"),
    entry(ClipperEngineId::Phase, 2, "PHASE", "Done"),
    entry(ClipperEngineId::Lofi, 3, "LOFI", "Done"),
    entry(ClipperEngineId::Sample, 4, "SAMPLE", "Done (IMA ADPCM ROM)"),
    entry(ClipperEngineId::Formant, 5, "FORMANT", "Done"),
    entry(ClipperEngineId::Trio, 6, "TRIO", "Done"),
    entry(ClipperEngineId::Drawbar, 7, "DRAWBAR", "Done"),
    entry(ClipperEngineId::Grain, 8, "GRAIN", "Done (granular over SAMPLE ROM)"),
    entry(ClipperEngineId::Fm6, 9, "FM6", "Done (msfa core + factory)"),
    entry(ClipperEngineId::Phys, 10, "PHYS", "Done (DaisySP/Rings Q fixed-point)"),
    entry(ClipperEngineId::Noise, 11, "NOISE", "Done"),
    entry(ClipperEngineId::Hybrid, 12, "HYBRID", "Done (vendored factory patches)"),
    entry(ClipperEngineId::Wave, 13, "WAVE", "Done"),
    entry(ClipperEngineId::Acid, 14, "ACID", "Done"),
    entry(ClipperEngineId::Strings, 15, "STRINGS", "Done"),
    entry(ClipperEngineId::Macro, 16, "MACRO", "Done"),
    entry(ClipperEngineId::Vps, 17, "VPS", "Done"),
    entry(ClipperEngineId::Terrain, 18, "TERRAIN", "Done"),
    entry(ClipperEngineId::Fmx, 19, "FMX", "Done (WAVE/PM/FM/RING + factory)"),
    entry(ClipperEngineId::Wseq, 20, "WSEQ", "Done"),
    entry(ClipperEngineId::Juno, 21, "JUNO", "Done"),
    entry(ClipperEngineId::Vector, 22, "VECTOR", "Done"),
];

pub const CLIPPER_ENGINE_COUNT: usize = CLIPPER_ENGINE_CATALOG.len();

const fn entry(
    id: ClipperEngineId,
    clipper_index: u8,
    name: &'static str,
    effort_note: &'static str,
) -> ClipperEngineCatalogEntry {
    ClipperEngineCatalogEntry {
        id,
        clipper_index,
        name,
        ported: matches!(
            id,
            ClipperEngineId::Lofi
                | ClipperEngineId::Noise
                | ClipperEngineId::Acid
                | ClipperEngineId::Analog
                | ClipperEngineId::Strings
                | ClipperEngineId::Phase
                | ClipperEngineId::Digital
                | ClipperEngineId::Formant
                | ClipperEngineId::Drawbar
                | ClipperEngineId::Trio
                | ClipperEngineId::Wave
                | ClipperEngineId::Juno
                | ClipperEngineId::Vps
                | ClipperEngineId::Terrain
                | ClipperEngineId::Macro
                | ClipperEngineId::Vector
                | ClipperEngineId::Wseq
                | ClipperEngineId::Phys
                | ClipperEngineId::Sample
                | ClipperEngineId::Grain
                | ClipperEngineId::Hybrid
                | ClipperEngineId::Fm6
                | ClipperEngineId::Fmx
        ),
        effort_note,
    }
}

pub fn clipper_engine_meta(id: ClipperEngineId) -> &'static ClipperEngineCatalogEntry {
    &CLIPPER_ENGINE_CATALOG[id as usize % CLIPPER_ENGINE_COUNT]
}