//! Jambox engine core: wavetable synth, four-operator FM playground, drum voices,
//! FX, and a **sample-accurate** sequencer clock.
//!
//! Architecture law (see `PLAN.md`): the UI is never on the audio or sequencer hot
//! path. This crate has no I/O and no threads. The host binary feeds it timestamped
//! [`Command`]s and calls [`JamboxEngine::render`] from the audio callback.
//!
//! Two properties matter more than features here:
//!
//! 1. **Sample accuracy.** Sequencer events land on an exact frame inside the block,
//!    not on the block boundary, so a loop cannot drift or drop a beat.
//! 2. **No allocation after [`JamboxEngine::new`].** Every buffer is sized up front;
//!    `render` only does arithmetic.

#![forbid(unsafe_code)]

mod engines;
mod arp;
mod br;
mod br_audit;
mod space;
mod space_audit;
mod clip;
mod command;
mod dj;
mod dj_analysis;
mod drums;
mod engine;
mod fm;
mod dx7;
mod melody;
mod fx;
mod kaoss;
mod tempo_fx;
mod mix;
mod osc;
mod punch;
mod repeat;
mod seq_cue;
mod track_preview;
mod transport;
mod voice;
mod wavetable;

pub use engines::{
    bench_clipper_acid, bench_clipper_analog, bench_clipper_digital, bench_clipper_drawbar,
    bench_clipper_formant, bench_clipper_juno, bench_clipper_lofi, bench_clipper_macro,
    bench_clipper_noise, bench_clipper_phase, bench_clipper_phys, bench_clipper_grain, bench_clipper_fmx, bench_clipper_fm6, bench_clipper_hybrid, bench_clipper_sample, bench_clipper_strings, bench_clipper_terrain,
    bench_clipper_trio, bench_clipper_vector, bench_clipper_vps, bench_clipper_wave,
    bench_clipper_wseq, clipper_engine_meta, pack_clipper_param, unpack_clipper_param, BenchReport,
    ClipperEngineCatalogEntry, ClipperEngineId, ClipperSynth, KeysBackend, KeysEngineHost,
    KeysEngineRegistry, CLIPPER_ACID_PARAM_LABELS, CLIPPER_ANALOG_PARAM_LABELS,
    CLIPPER_DIGITAL_PARAM_LABELS, CLIPPER_DRAWBAR_PARAM_LABELS, CLIPPER_ENGINE_COUNT,
    CLIPPER_FORMANT_PARAM_LABELS, CLIPPER_JUNO_PARAM_LABELS, CLIPPER_LOFI_PARAM_LABELS,
    CLIPPER_MACRO_PARAM_LABELS, CLIPPER_NOISE_PARAM_LABELS, CLIPPER_PARAM_COUNT,
    CLIPPER_PHASE_PARAM_LABELS, CLIPPER_PHYS_PARAM_LABELS, CLIPPER_GRAIN_PARAM_LABELS, CLIPPER_HYBRID_PARAM_LABELS, CLIPPER_FM6_PARAM_LABELS, CLIPPER_FMX_PARAM_LABELS, CLIPPER_SAMPLE_PARAM_LABELS, CLIPPER_STRINGS_PARAM_LABELS, CLIPPER_TERRAIN_PARAM_LABELS,
    CLIPPER_TRIO_PARAM_LABELS, CLIPPER_VECTOR_PARAM_LABELS, CLIPPER_VPS_PARAM_LABELS,
    CLIPPER_WAVE_PARAM_LABELS, CLIPPER_WSEQ_PARAM_LABELS, KEYS_BACKEND_COUNT, MAX_CLIPPER_VOICES,
};
pub use arp::{
    walk_notes, ArpDivision, ArpEvent, ArpOrder, Arpeggiator, MAX_ARP_EVENTS_PER_BLOCK,
    MAX_ARP_OCTAVES, MAX_ARP_POOL, MAX_ARP_STEPS,
};
pub use space::{
    pack_space_param, space_air_cutoff_hz, space_distance_gain, space_itd_s, space_pad_to_polar,
    space_polar_to_pad, unpack_space_param, SpaceParams, SpaceSpatializer, SPACE_ITD_MAX_S,
    SPACE_PAD_HEAD_RADIUS, SPACE_PARAM_COUNT, SPACE_SLIDER_COUNT, SPACE_SLIDER_LABELS,
    SPACE_UI_AZIM, SPACE_UI_DIST, SPACE_UI_DOPPLER, SPACE_UI_ELEV, SPACE_UI_LEVEL,
    SPACE_UI_RANGE, SPACE_UI_ROOM, SPACE_UI_SPREAD,
};
pub use br_audit::{br_slider_needs_unison, br_unison_gate_open, run_br_audit, AuditRow, AuditVerdict};
pub use space_audit::{
    run_space_audit, SpaceAuditRow, SpaceAuditVerdict,
};
pub use br::{
    br_slider_index, br_ui_param_index, pack_br_param, stack_octave_gain, unpack_br_param,
    br_filter_display, br_filter_from_legacy, br_filter_lp_hp_amounts, br_pitch_display,
    br_pitch_swoop_semis, br_pitch_unit_from_legacy_positive,
    br_poly_gain, br_unison_outer_span_cents, br_unison_spread_half_cents, br_unison_voice_cents,
    unison_voice_mix,
    BrPatch, BrPreset, BrSynth, BR_FILTER_CENTER_UNIT, BR_PAGE_LABELS, BR_PITCH_CENTER_UNIT,
    BR_UNISON_SPREAD_MAX_CENTS,
    BR_PARAM_COUNT, BR_PRESET_COUNT, BR_PRESETS, BR_SLIDER_LABELS, BR_SLIDERS_PER_PAGE,
    BR_UNISON_MAX, MAX_BR_VOICES,
};
pub use melody::MelodyEngine;
pub use clip::{
    Clip, ClipEvent, ClipEventKind, ClipSlot, ClipVoice, LaunchMode, SeqLoopCue, Sequencer,
    MAX_CLIPS, SEQ_CLIP_SLOT, SEQ_DRUM_MIX_SLOT, SEQ_KAOSS_MIX_SLOT,
};
pub use mix::{morph_side, note_presence, note_sweep, sweep_gains, width_gains, MixSource};
pub use osc::{br_saw_pulse_mix, goertzel_mag, poly_blep, pulse_polyblep, saw_polyblep};
pub use command::{
    Command, EmitMode, FxParam, FxTarget, ScheduledCommand, SynthParam, MAX_BLOCK_COMMANDS,
};
pub use punch::{
    boost_send_mix, punch_grid_band, punch_grid_index, punch_grid_label, punch_index_for_knob_cc,
    punch_index_for_pad_note,
    punch_slot_has_grid, PunchBufferPrio, PunchGridMode, PunchRack, PunchRptMode, PunchSource, PUNCH_CRUSH, PUNCH_DROP,
    PUNCH_GRID_BEATS, PUNCH_GRID_LABELS, PUNCH_GRID_TICKS, PUNCH_HPF, PUNCH_KNOB_CCS, PUNCH_LABELS,
    punch_hpf_cutoff_hz, punch_lpf_cutoff_hz, punch_lpf_tone, punch_svf_highpass_sample,
    punch_svf_lowpass_sample, PUNCH_LPF, PUNCH_PAD_COUNT, PUNCH_PAD_NOTES, PUNCH_RPT, PUNCH_SEND,
    PUNCH_SLICE, PUNCH_TAPE,
};
pub use dj::{
    crossfader_gains, dj_grid_cell, dj_pad_for_note, loop_beats, loop_label, master_gain,
    tempo_ratio, tempo_ratio_unclamped, tempo_unit, xfade_from_knob, DjButton, DjCommand, DjDeckStatus, DjFilter, DjMixer, DjParam,
    DjStatus, DjTrack, DJ_DECKS, DJ_DEFAULT_LEVEL, DJ_DEFAULT_MASTER, DJ_KNOB_PARAMS,
    DJ_LOOP_EXP_DEFAULT, DJ_LOOP_EXP_MAX, DJ_LOOP_EXP_MIN, DJ_LOOP_HOLD_SEC, DJ_TEMPO_RANGE,
    DJ_XFADE_KNOB_HI, DJ_XFADE_KNOB_LO,
};
pub use dj_analysis::{detect_beat_grid, overview, BeatGrid, DJ_BPM_MAX, DJ_BPM_MIN, DJ_OVERVIEW_BINS};
pub use drums::{
    drum_model_for_note, live_tone, preview_drum, DrumKit, DrumMacros, DrumModel, DRUM_MODEL_COUNT,
    DRUM_PREVIEW_SAMPLES, DRUM_PREVIEW_SEC, DRUM_PREVIEW_SR,
};
pub use engine::{
    tone_lfo_hz_from_unit, EngineStatus, JamboxEngine, MidiOutSink, MAX_MIDI_OUT, MAX_RENDER_BLOCK,
    TONE_LFO_HZ_MAX, TONE_LFO_HZ_MIN,
};
pub use fm::{
    clang_index, clang_label, clang_ratio, fm_recipe, fm_recipe_patch, pack_fm_link,
    unpack_fm_link, FmOpParams, FmPatch, FmRecipe, FmSynth, CLANG_LABELS, CLANG_RATIOS,
    FM_OP_COUNT, LEGACY_FM_OP_COUNT, FM_RECIPES, FM_RECIPE_COUNT, MAX_FM_VOICES, OP_COLORS, OP_NAMES,
};
pub use dx7::{
    algo_graph, algo_label, algorithm, decode_bank_sysex, decode_sysex_file, decode_voice_sysex,
    dx7_slider_field, encode_bank_sysex, encode_voice_from_155, encode_voice_sysex, factory_name,
    feedback, op_base, pack_155_to_128, pack_dx7_param, patch_name, set_patch_name,
    unpack_128_to_155, unpack_dx7_param, Dx7AlgoGraph, Dx7OpField, Dx7SysexPayload, Dx7Synth,
    DX7_BANK_VOICES, DX7_FACTORY_COUNT, DX7_OP_COUNT, DX7_PACKED_BYTES, DX7_PATCH_BYTES,
    MAX_DX7_VOICES, OP_COLORS as DX7_OP_COLORS, OP_NAMES as DX7_OP_NAMES,
};
pub use dx7::patch::{
    OP_DET, OP_L1, OP_OL, OP_R1, VOICE_ALG, VOICE_FB, VOICE_LFS, VOICE_LFW, VOICE_LPMS, VOICE_PR1,
    VOICE_TRNSP,
};
pub use fx::{
    FxParams, FxUnit, DELAY_TIME_SEC_MIN, DELAY_TIME_SEC_SPAN, FLANGER_RATE_HZ_MIN,
    FLANGER_RATE_HZ_SPAN,
};
pub use tempo_fx::{
    tempo_fx_delay_sec, tempo_fx_delay_unit, tempo_fx_flanger_rate_unit, tempo_fx_grid_index,
    tempo_fx_grid_label, tempo_fx_lfo_hz, tempo_fx_tone_lfo_unit, TEMPO_FX_GRID_BEATS,
    TEMPO_FX_GRID_LABELS, TEMPO_FX_GRID_TICKS,
};
pub use kaoss::{
    apply_center_deadzone, kaoss_scale, kaoss_scale_index_by_id, migrate_legacy_scale_index,
    note_at_x, note_index_at_x, pack_xy, scale_notes, slew_bend, stick_note_x, tone_at_y,
    unpack_xy, velocity_at_y, y_to_bend_semis, set_kaoss_y_range, kaoss_y_range, clamp_y_range,
    DEFAULT_Y_BEND_SEMIS, DEFAULT_Y_VEL_MIN, DEFAULT_Y_VEL_MAX, KaossMapper, KaossScale, LatestTouch, TouchDelta,
    BEND_CENTER_DEADZONE, BEND_SLEW_SEMIS_PER_SEC, DEFAULT_KAOSS_SCALE_INDEX, DEFAULT_ROOT_MIDI,
    KAOSS_SCALES, MAX_TOUCH_VOICES, NOTE_NAMES, PITCH_BEND_RANGE_SEMIS,
};
pub use repeat::{
    hw_repeat_owner, note_from_hw_repeat_owner, RepeatDivision, RepeatEvent, RepeatRack,
    HW_REPEAT_OWNER_BASE, MAX_REPEAT_EVENTS_PER_BLOCK, MAX_REPEAT_LANES,
};
pub use seq_cue::SeqCueClick;
pub use track_preview::TrackPreview;
pub use transport::{Quantize, Transport, PPQ};
pub use voice::{release_drift_semis, VoiceContext, VoicePool, MAX_VOICES};
pub use wavetable::{WaveBank, TABLE_MASK, TABLE_PEAK, TABLE_SIZE};

/// MIDI channel used for drum voices (channel 10, zero-based).
pub const DRUM_CHANNEL: u8 = 9;
