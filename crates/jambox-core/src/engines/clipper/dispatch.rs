//! Enum dispatch for per-voice Clipper render (no `dyn` in the audio path).

use super::acid::acid_render_block;
use super::analog::analog_render_block_model;
use super::digital::digital_render_block;
use super::drawbar::{drawbar_render_block, DrawbarTrkState};
use super::fm6::{fm6_render_block, Fm6PartState};
use super::fmx::fmx_render_block;
use super::formant::formant_render_block;
use super::grain::{grain_render_block, GrainArena};
use super::hybrid::hybrid_render_block;
use super::juno::juno_render_block;
use super::lofi::lofi_render_block;
use super::macro_osc::macro_render_block;
use super::noise::noise_render_block;
use super::phase::phase_render_block;
use super::phys::{phys_render_block, PhysArena};
use super::sample::sample_render_block;
use super::strings::{strings_render_block, StringsLfoState};
use super::terrain::terrain_render_block;
use super::trio::trio_render_block;
use super::vector::vector_render_block_model;
use super::vps::vps_render_block;
use super::wave::wave_render_block_model;
use super::wseq::wseq_render_block;
use super::voice_state::MacroSharedState;
use super::{ClipperEngineId, ClipperVoice, CLIPPER_PARAM_COUNT};

pub(super) fn dispatch_render_ctl_voice(
    engine: ClipperEngineId,
    v: &mut ClipperVoice,
    params: &[u8; CLIPPER_PARAM_COUNT],
    note: f32,
    sr: f32,
    adsr: f32,
    vel: u8,
    releasing: bool,
    filter_model: i32,
    chunk: usize,
    phys_arena: &mut PhysArena,
    grain_arena: &mut GrainArena,
    fm6_part: &Fm6PartState,
    drawbar: &DrawbarTrkState,
    drawbar_acc: &mut [i32],
    macro_shared: &MacroSharedState,
    scratch: &mut [f32],
) {
    scratch[..chunk].fill(0.0);
    match engine {
        ClipperEngineId::Drawbar => drawbar_render_block(
            &mut v.drawbar, drawbar, note, sr, adsr, &mut drawbar_acc[..chunk], &mut scratch[..chunk],
        ),
        ClipperEngineId::Trio => trio_render_block(&mut v.trio, params, note, sr, adsr, &mut scratch[..chunk]),
        ClipperEngineId::Wave => wave_render_block_model(
            &mut v.wave, params, note, sr, adsr, filter_model, &mut scratch[..chunk],
        ),
        ClipperEngineId::Juno => juno_render_block(&mut v.juno, params, note, sr, adsr, &mut scratch[..chunk]),
        ClipperEngineId::Vps => vps_render_block(&mut v.vps, params, note, sr, adsr, &mut scratch[..chunk]),
        ClipperEngineId::Terrain => terrain_render_block(&mut v.terrain, params, note, sr, adsr, &mut scratch[..chunk]),
        ClipperEngineId::Macro => macro_render_block(
            &mut v.macro_osc, macro_shared, params, note, sr, adsr, &mut scratch[..chunk],
        ),
        ClipperEngineId::Vector => vector_render_block_model(
            &mut v.vector, params, note, sr, adsr, filter_model, &mut scratch[..chunk],
        ),
        ClipperEngineId::Wseq => wseq_render_block(&mut v.wseq, params, note, sr, adsr, &mut scratch[..chunk]),
        ClipperEngineId::Phys => phys_render_block(
            phys_arena, &mut v.phys, params, note, vel, sr, adsr, 0, &mut scratch[..chunk],
        ),
        ClipperEngineId::Sample => sample_render_block(&mut v.sample, params, note, sr, adsr, &mut scratch[..chunk]),
        ClipperEngineId::Grain => grain_render_block(
            grain_arena, &mut v.grain, params, note, sr, adsr, 1, !releasing, &mut scratch[..chunk],
        ),
        ClipperEngineId::Hybrid => hybrid_render_block(
            &mut v.hybrid, params, note, sr, adsr, !releasing, &mut scratch[..chunk],
        ),
        ClipperEngineId::Fm6 => fm6_render_block(
            fm6_part, &mut v.fm6, params, note, sr, adsr, !releasing, &mut scratch[..chunk],
        ),
        ClipperEngineId::Fmx => fmx_render_block(
            &mut v.fmx, params, note, sr, adsr, !releasing, &mut scratch[..chunk],
        ),
        _ => {}
    }
}

pub(super) fn dispatch_render_block_voice(
    engine: ClipperEngineId,
    v: &mut ClipperVoice,
    params: &[u8; CLIPPER_PARAM_COUNT],
    note: f32,
    pitch_mul: f32,
    sr: f32,
    adsr: f32,
    voice_amp: f32,
    filter_model: i32,
    strings_lfo: &StringsLfoState,
    formant_nz: &mut i32,
    n: usize,
    scratch: &mut [f32],
) {
    scratch[..n].fill(0.0);
    match engine {
        ClipperEngineId::Lofi => lofi_render_block(&mut v.lofi, params, note, pitch_mul, sr, adsr, &mut scratch[..n]),
        ClipperEngineId::Noise => noise_render_block(&mut v.noise, params, note, sr, adsr, &mut scratch[..n]),
        ClipperEngineId::Acid => acid_render_block(&mut v.acid, params, note, sr, adsr, &mut scratch[..n]),
        ClipperEngineId::Analog => analog_render_block_model(
            &mut v.analog, params, note, sr, adsr, filter_model, &mut scratch[..n],
        ),
        ClipperEngineId::Strings => strings_render_block(
            &mut v.strings, strings_lfo, params, note, sr, adsr, &mut scratch[..n],
        ),
        ClipperEngineId::Phase => phase_render_block(&mut v.phase, params, note, sr, adsr, voice_amp, &mut scratch[..n]),
        ClipperEngineId::Digital => digital_render_block(&mut v.digital, params, note, sr, adsr, &mut scratch[..n]),
        ClipperEngineId::Formant => formant_render_block(
            &mut v.formant, formant_nz, params, note, sr, adsr, &mut scratch[..n],
        ),
        ClipperEngineId::Drawbar | ClipperEngineId::Trio | ClipperEngineId::Wave | ClipperEngineId::Juno
        | ClipperEngineId::Vps | ClipperEngineId::Terrain | ClipperEngineId::Macro | ClipperEngineId::Vector
        | ClipperEngineId::Wseq | ClipperEngineId::Phys | ClipperEngineId::Sample | ClipperEngineId::Grain
        | ClipperEngineId::Hybrid | ClipperEngineId::Fm6 | ClipperEngineId::Fmx => {}
        _ => {}
    }
}