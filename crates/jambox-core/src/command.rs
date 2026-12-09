//! Commands the UI sends to the audio thread.
//!
//! Every variant is `Copy` and free of heap data so it can cross a lock-free ring
//! without allocating. A command carries the frame it should take effect on, which
//! is what lets a knob move or a pad hit land mid-block instead of being smeared to
//! the next buffer boundary.

use crate::clip::LaunchMode;
use crate::repeat::RepeatDivision;
use crate::transport::Quantize;

/// Commands applied per block. Anything beyond this in one block is applied at the
/// block end rather than dropped.
pub const MAX_BLOCK_COMMANDS: usize = 256;

/// Which FX insert a change is aimed at (see `PLAN.md` FX routing table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxTarget {
    /// One wavetable voice, by bank index.
    Voice(u16),
    /// One drum model, by kit index.
    Drum(u8),
    /// The shared "all drums" kit bus.
    DrumGroup,
    /// Master mix bus.
    Bus,
    /// Clip slot insert (phrase pad or SEQ).
    Clip(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxParam {
    Drive,
    DelayTime,
    DelayFb,
    DelayMix,
    ReverbSize,
    ReverbMix,
    FlangerMix,
    FlangerRate,
    FlangerDepth,
    FlangerFb,
    ChorusMix,
    ChorusRate,
    ChorusDepth,
    PhaserMix,
    PhaserRate,
    PhaserDepth,
    PhaserFb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SynthParam {
    Morph,
    Tone,
    Level,
    Attack,
    /// 0..1 → exponential decay time (peak → sustain while gated).
    Decay,
    /// 0..1 sustain *level* after decay (not the sustain pedal — see [`Self::Sustain`]).
    SustainLevel,
    Release,
    /// 0..1, center 0.5. Each note glides this far in semitones across its release.
    /// 0 = −12 st, 0.5 = none, 1 = +12 st.
    ReleaseDrift,
    VibratoDepth,
    VibratoRate,
    /// 0..1 mod-wheel amount. Vibrato depth is scaled by max(this, VibratoAlways).
    VibratoMod,
    /// 0..1 always-on vibrato amount (Kaoss VIB). Combined with the mod wheel.
    VibratoAlways,
    /// 0..1 pad Y → exponential tone-LFO rate (Kaoss WAH). See `tone_lfo_hz_from_unit`.
    ToneLfoRate,
    /// 0..1 amount. 0 = sticky tone knob; 1 = LFO sweeps the filter 0..1.
    ToneLfoAmount,
    PitchBend,
    DrumPitch,
    DrumDecay,
    DrumNoise,
    DrumTone,
    /// Per-voice loudness on the drum WAVE screen. 0.5 is the designed level.
    DrumAmp,
    DrumLevel,
    /// 0..1 mic / line trim onto the master bus (0 = muted, safe default).
    InputLevel,
    /// 0..1 left/right sweep (0 = hard left, 0.5 = center, 1 = hard right).
    Sweep,
    /// 0..1 wavetable stereo width. 0 = dual-mono, 1 = A/B split + keyboard pan.
    Width,
    /// Sustain pedal (CC64). ≥0.5 holds live keys after note-off.
    Sustain,
    /// 0 = wavetable melody, 1 = four-operator FM playground.
    FmEnable,
    /// Recipe index as a raw number (not 0..1). See `fm::FM_RECIPES`.
    FmRecipe,
    /// Selected operator 0..5 as a raw number (not 0..1).
    FmOp,
    /// Packed draw: integer link index (A–D: `from + to*4`; E/F: `16 + from + to*6`),
    /// fraction is amount. See `fm::pack_fm_link`.
    FmConnect,
    /// Wipe the 6×6 draw matrix. Value ignored.
    FmClear,
    /// Selected-op fold (sine → square).
    FmBright,
    /// Selected-op ratio into `CLANG_RATIOS`.
    FmClang,
    /// Selected-op envelope morph.
    FmHit,
    /// Selected-op audio mix (how much you hear it).
    FmTail,
    /// Selected-op sustain level (held level while the key is down).
    FmSustain,
    /// FM stereo width 0..1 (key-tracked pan). 0 = dual mono.
    FmWidth,
    /// ≥0.5 enables last-note-wins mono + legato for live FM keys.
    FmMono,
    /// 0..1 portamento time while mono (0 = instant).
    FmGlide,
    /// ≥0.5 enables Clipper ACID mono (default); &lt;0.5 = poly per-voice (FM pattern).
    AcidMono,
    /// 0 = wavetable melody, 1 = BR (Blade Runner) engine.
    BrEnable,
    /// 0 = normal keys panning, 1 = binaural SPACE mode on the keys bus.
    SpaceEnable,
    /// Packed SPACE param (azimuth, elevation, distance, range, room, spread,
    /// doppler): index in the integer part, 0..1 unit ×0.01 in the fraction.
    /// See `space::pack_space_param`.
    SpaceParam,
    /// Preset index as a raw number. See `br::BR_PRESETS`.
    BrPreset,
    /// Packed BR knob: index 0..21 in the integer part, 0..1 unit ×0.01 in the fraction.
    /// See `br::pack_br_param`.
    BrParam,
    /// 0 = wavetable melody, 1 = Clipper keys engine host.
    ClipperEnable,
    /// Clipper `ENGINES[]` index as a raw number. See `ClipperEngineId`.
    ClipperEngine,
    /// Packed Clipper K1-K8 param: index 0..7 + unit ×0.0099. See `pack_clipper_param`.
    ClipperParam,
    /// Unified keys backend 0=SYNTH, 1=FM, 2=BR, 3=SPACE, 4=CLIP. See `KeysBackend`.
    KeysBackend,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    /// Phrase / SEQ / song playback. Lives on a separate keys bus so the live
    /// tone knob cannot rewrite a pad or an already-recorded layer. MIX trims
    /// this slot independently of live keys.
    ClipNoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
        slot: u8,
    },
    ClipNoteOff {
        channel: u8,
        note: u8,
    },
    /// Replay a recorded Kaoss gesture through the clip touch mapper.
    ClipTouchDown {
        owner: u32,
        x: u16,
        y: u16,
        slot: u8,
        mode: u8,
    },
    ClipTouchMove {
        owner: u32,
        x: u16,
        y: u16,
        slot: u8,
    },
    ClipTouchUp {
        owner: u32,
        slot: u8,
    },
    /// Release everything with its normal tail.
    AllNotesOff,
    /// Hard stop: kill voices, clips, and FX tails.
    Panic,
    SetSynth {
        param: SynthParam,
        value: f32,
    },
    /// One kit voice. `model` is `DrumModel::index()` (0..15).
    SetDrumMacro {
        model: u8,
        param: SynthParam,
        value: f32,
    },
    /// Live pad pressure on one kit voice. 0 = stored TONE slider;
    /// 1 = full bright. Does not rewrite the kit macro.
    SetDrumAftertouch {
        model: u8,
        amount: f32,
    },
    SetFx {
        target: FxTarget,
        param: FxParam,
        value: f32,
    },
    /// One EP-style punch-in pad. `slot` is 0..7 (RPT..CRUSH). `amount` 0 = off.
    /// `source` is keys / drums / mic ([`crate::PunchSource`]).
    SetPunchFx {
        source: u8,
        slot: u8,
        amount: f32,
    },
    /// Freeze the recent bus into a loop. `true` = grab & hold.
    SetPunchLock {
        source: u8,
        locked: bool,
    },
    /// Hold-to-grab: record that bus while `active`, commit loop on release.
    SetPunchGrab {
        source: u8,
        active: bool,
    },
    /// Buffer FX precedence (TAPE / RPT / DROP). See [`crate::PunchBufferPrio`].
    SetPunchBufferPrio {
        mode: u8,
    },
    /// When false, idle punch racks skip the history ring. Armed buffer FX,
    /// LOCK, and GRAB still record.
    SetPunchHistory {
        enabled: bool,
    },
    /// Mix the pre-punch bus alongside the wet FX chain. Default off.
    SetPunchDry {
        enabled: bool,
    },
    /// Dry capture on the headphone output. The audio callback skips render.
    SetInputBypass {
        enabled: bool,
    },
    /// RPT refresh vs hold. See [`crate::PunchRptMode`].
    SetPunchRptMode {
        mode: u8,
    },
    /// RPT / SLICE length: beat grid or a smooth span of the capture.
    SetPunchGrid {
        mode: u8,
    },
    SetMorphPair {
        a: u16,
        b: u16,
    },
    SetTempo {
        bpm: f32,
    },
    SetBeatsPerBar {
        beats: u8,
    },
    LaunchClip {
        slot: u8,
        quantize: Quantize,
    },
    StopClip {
        slot: u8,
        quantize: Quantize,
    },
    StopAllClips,
    SetClipMode {
        slot: u8,
        mode: LaunchMode,
    },
    SetClipGain {
        slot: u8,
        value: f32,
    },
    /// SEQ mode loop-start click (sine on the master bus; not the drum kit).
    SetSeqCueBeep {
        enabled: bool,
    },
    /// Internal: fire one cue click at `frame_in_block`.
    SeqCueClick {
        accent: bool,
    },
    StartRepeat {
        owner: u32,
        channel: u8,
        note: u8,
        velocity: u8,
        division: RepeatDivision,
    },
    StopRepeat {
        owner: u32,
    },
    StopAllRepeats,
    /// Internal event produced by the repeat rack. Keeping the owner attached
    /// lets a stop command earlier in the same block invalidate a queued hit.
    RepeatHit {
        owner: u32,
        channel: u8,
        note: u8,
        velocity: u8,
    },
    /// KAOSS contact down. `x`/`y` are 0..65535 so the command stays `Copy`.
    TouchDown {
        owner: u32,
        x: u16,
        y: u16,
        channel: u8,
        velocity: u8,
    },
    TouchUp {
        owner: u32,
    },
    TouchCancel {
        owner: u32,
    },
    /// Rebuild the KAOSS note lattice (scale/key/range). Active contacts keep
    /// ownership; the next move retunes to the new lattice.
    SetKaossScale {
        scale_index: u8,
        key: u8,
        root_midi: u8,
        octaves: u8,
    },
    /// Clip (`target=0`), kaoss (`target=1`), or arp (`target=2`) emit mode.
    SetEmitMode {
        target: u8,
        mode: u8,
    },
    /// Enable/configure the key-relative arpeggiator.
    /// `capture` false keeps latched playback running without reseeding from live notes.
    SetArp {
        enabled: bool,
        latch: bool,
        order: u8,
        division: u8,
        octaves: u8,
        gate: u8,
        capture: bool,
    },
    SetArpStep {
        index: u8,
        interval: i8,
    },
    SetArpLen {
        len: u8,
    },
    /// Internal event produced by the arpeggiator clock.
    ArpVoice {
        channel: u8,
        note: u8,
        velocity: u8,
        on: bool,
    },
    /// DJ deck transport, loops, sync, and mixer controls.
    Dj(crate::dj::DjCommand),
    /// Push raw MIDI bytes onto the engine USB/DIN out sink (no local voice).
    MidiEmit {
        status: u8,
        d1: u8,
        d2: u8,
    },
    /// Finger-drumming practice mode (metronome + call/response).
    PracticeStart,
    PracticeStop,
    SetPracticeBpm {
        bpm: f32,
    },
    SetPracticeSubdiv {
        subdiv: u8,
    },
    SetPracticeClickVol {
        volume: f32,
    },
    SetPracticeCountIn {
        bars: u8,
    },
    SetPracticePreset {
        id: u8,
    },
    /// Internal: metronome click scheduled by the practice clock.
    PracticeClick {
        accent: bool,
    },
    /// Internal: call-phase pattern note (triggers kit, not scored as user).
    PracticeCallNote {
        note: u8,
        velocity: u8,
    },
}

/// Where clip / kaoss sound and MIDI should go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum EmitMode {
    Local = 0,
    Usb = 1,
    #[default]
    Both = 2,
}

impl EmitMode {
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Usb,
            2 => Self::Both,
            _ => Self::Local,
        }
    }

    pub fn includes_local(self) -> bool {
        matches!(self, Self::Local | Self::Both)
    }

    pub fn includes_usb(self) -> bool {
        matches!(self, Self::Usb | Self::Both)
    }
}

/// A command plus the frame within the block where it takes effect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduledCommand {
    pub frame: u32,
    pub command: Command,
}

impl ScheduledCommand {
    pub fn now(command: Command) -> Self {
        Self { frame: 0, command }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_plain_copy_data() {
        fn assert_copy<T: Copy>() {}
        assert_copy::<Command>();
        assert_copy::<ScheduledCommand>();
    }

    #[test]
    fn command_stays_small_enough_for_a_ring() {
        // Guard against someone adding a String or Vec to the hot-path type.
        // TouchDown packs two u16 coordinates; keep this well under a cache line
        // so a String/Vec cannot sneak onto the audio ring.
        assert!(std::mem::size_of::<Command>() <= 24);
    }
}
