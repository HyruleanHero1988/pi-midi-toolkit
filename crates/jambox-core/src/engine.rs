//! The jambox engine: one `render` call per audio block.
//!
//! Ordering law: commands and clip events are resolved to a **frame**, the block is
//! split at those frames, and each span is rendered independently. A pad hit at
//! frame 300 of a 512-frame buffer is heard at frame 300 — not at the next boundary.

use midi_core::MidiEvent;

use crate::arp::{ArpDivision, ArpEvent, ArpOrder, Arpeggiator, MAX_ARP_EVENTS_PER_BLOCK};
use crate::clip::{
    Clip, ClipEventKind, ClipVoice, LaunchMode, SeqEvent, SeqLoopCue, Sequencer, MAX_CLIPS,
    MAX_SLOT_RELEASES, SEQ_CLIP_SLOT, SEQ_KAOSS_MIX_SLOT,
};
use crate::seq_cue::SeqCueClick;
use crate::command::{
    Command, EmitMode, FxParam, FxTarget, ScheduledCommand, SynthParam, MAX_BLOCK_COMMANDS,
};
use crate::drums::{
    drum_model_for_note, DrumKit, DrumMacros, DrumModel, DRUM_MODEL_COUNT, MAX_DRUM_HITS,
};
use crate::br::BrSynth;
use crate::engines::{ClipperEngineId, ClipperSynth, KeysBackend, KeysEngineHost};
use crate::space::SpaceSpatializer;
use crate::fm::FmSynth;
use crate::fx::{FxParams, FxUnit};
use crate::kaoss::{unpack_xy, KaossMapper, LatestTouch, TouchDelta};
use crate::mix::MixSource;
use crate::punch::{boost_send_mix, PunchRack, PunchSource, PUNCH_PAD_COUNT};
use crate::repeat::{
    note_from_hw_repeat_owner, RepeatEvent, RepeatRack, MAX_REPEAT_EVENTS_PER_BLOCK,
};
use crate::transport::Transport;
use crate::voice::{VoiceContext, VoicePool, MAX_VOICES};
use crate::wavetable::{WaveBank, TABLE_SIZE};
use crate::DRUM_CHANNEL;

/// Max MIDI events the engine emits per block (clip playback → USB out).
pub const MAX_MIDI_OUT: usize = 128;
/// Largest audio block the engine preallocates for.
///
/// bcm2835 Headphones with cpal `BufferSize::Default` often callbacks at the
/// full ALSA buffer (~4410 frames at 44.1 kHz), not the period. Rendering only
/// 2048 of those left a silent tail every callback — choppy audio on the Pi.
pub const MAX_RENDER_BLOCK: usize = 8192;
const MAX_BLOCK: usize = MAX_RENDER_BLOCK;
/// Makeup gain before the soft limiter — Pi line/headphone out is timid,
/// but 1.65 + ALSA PCM at +4 dB was slamming the PWM jack into grit.
const OUTPUT_MAKEUP: f32 = 1.25;
/// Extra kit bus gain, matching Python `DRUM_BUS_GAIN`.
const DRUM_BUS_GAIN: f32 = 1.55;
/// Note repeat starts on the next division line instead of on the press.
const REPEAT_QUANTIZE_START: bool = true;

const ATTACK_SEC_MIN: f32 = 0.002;
const ATTACK_SEC_MAX: f32 = 0.400;
const DECAY_SEC_MIN: f32 = 0.010;
const DECAY_SEC_MAX: f32 = 1.200;
const RELEASE_SEC_MIN: f32 = 0.010;
const RELEASE_SEC_MAX: f32 = 0.800;

/// Slow filter sweep at the bottom of the WAH pad.
pub const TONE_LFO_HZ_MIN: f32 = 0.3;
/// Fast auto-wah at the top of the WAH pad.
pub const TONE_LFO_HZ_MAX: f32 = 10.0;

/// Pad Y 0..1 → tone-LFO rate. Exponential so the lower half stays a slow sweep.
pub fn tone_lfo_hz_from_unit(unit: f32) -> f32 {
    let t = unit.clamp(0.0, 1.0);
    TONE_LFO_HZ_MIN * (TONE_LFO_HZ_MAX / TONE_LFO_HZ_MIN).powf(t)
}

/// Exponential knob → seconds, matching Python `set_attack` / `set_release`.
fn map_exp_time(unit: f32, min: f32, max: f32) -> f32 {
    min * (max / min).powf(unit.clamp(0.0, 1.0))
}

/// Resonant lowpass for keys brightness (Kaoss Y / MPK tone knob).
/// `tone` 0 = dark, 1 = open/bypass. Matches Python `apply_tone_lowpass`.
fn apply_tone_lowpass(buf: &mut [f32], tone: f32, lp: &mut f32, bp: &mut f32, sample_rate: f32) {
    if buf.is_empty() {
        return;
    }
    let tone = tone.clamp(0.0, 1.0);
    if tone >= 0.985 {
        *lp = buf[buf.len() - 1];
        *bp = 0.0;
        return;
    }
    let sr = sample_rate.max(8000.0);
    let fc = 90.0 * (8000.0_f32 / 90.0).powf(tone);
    let fc = fc.min(sr * 0.14);
    let f = (2.0 * std::f32::consts::PI * fc / sr).sin();
    let damp = 0.38 + 0.62 * tone;
    let mut l = *lp;
    let mut b = *bp;
    for s in buf.iter_mut() {
        l += f * b;
        let hp = *s - l - damp * b;
        b += f * hp;
        *s = l;
    }
    *lp = l;
    *bp = b;
}

/// Same SVF as [`apply_tone_lowpass`], with a per-sample sine on cutoff.
///
/// Live WAH now runs per voice; this helper stays as the coefficient reference.
#[allow(dead_code)]
fn apply_tone_lowpass_lfo(
    buf: &mut [f32],
    base_tone: f32,
    amount: f32,
    rate_hz: f32,
    phase: &mut f64,
    lp: &mut f32,
    bp: &mut f32,
    sample_rate: f32,
) {
    if buf.is_empty() {
        return;
    }
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.01 {
        apply_tone_lowpass(buf, base_tone, lp, bp, sample_rate);
        return;
    }
    let sr = sample_rate.max(8000.0);
    let phase_inc = std::f64::consts::TAU * rate_hz.max(0.01) as f64 / sr as f64;
    let base = base_tone.clamp(0.0, 1.0);
    let mut l = *lp;
    let mut b = *bp;
    for s in buf.iter_mut() {
        *phase += phase_inc;
        if *phase > std::f64::consts::TAU {
            *phase %= std::f64::consts::TAU;
        }
        let lfo = 0.5 + 0.5 * (*phase).sin() as f32;
        let tone = (base * (1.0 - amount) + lfo * amount).clamp(0.0, 1.0);
        if tone >= 0.985 {
            l = *s;
            b = 0.0;
            continue;
        }
        let fc = 90.0 * (8000.0_f32 / 90.0).powf(tone);
        let fc = fc.min(sr * 0.14);
        let f = (2.0 * std::f32::consts::PI * fc / sr).sin();
        let damp = 0.38 + 0.62 * tone;
        l += f * b;
        let hp = *s - l - damp * b;
        b += f * hp;
        *s = l;
    }
    *lp = l;
    *bp = b;
}

/// Frame-tagged MIDI produced by the engine (clip playback), for USB/DIN out.
pub struct MidiOutSink {
    events: [(u32, MidiEvent); MAX_MIDI_OUT],
    len: usize,
}

impl Default for MidiOutSink {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiOutSink {
    pub fn new() -> Self {
        Self {
            events: [(
                0,
                MidiEvent::ChannelPressure {
                    channel: 0,
                    pressure: 0,
                },
            ); MAX_MIDI_OUT],
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn push(&mut self, frame: u32, event: MidiEvent) {
        if self.len < MAX_MIDI_OUT {
            self.events[self.len] = (frame, event);
            self.len += 1;
        }
    }

    pub fn as_slice(&self) -> &[(u32, MidiEvent)] {
        &self.events[..self.len]
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Cheap snapshot for the UI. Copied out after each block; never blocks audio.
#[derive(Debug, Clone, Copy, Default)]
pub struct EngineStatus {
    pub position: u64,
    pub bpm: f32,
    pub active_voices: u16,
    pub active_drums: u16,
    pub active_repeats: u16,
    pub playing_clips: u16,
    pub peak: f32,
    pub arp_enabled: bool,
    pub arp_latched: bool,
    pub arp_root: u8,
    pub arp_step: u8,
    /// How many authored intervals the arp is playing.
    pub arp_len: u8,
    /// Intervals from the root, in press order. Unused slots stay 0.
    pub arp_steps: [i8; crate::arp::MAX_ARP_STEPS],
    /// BR master bus peak before the safety limiter (0 when BR is idle).
    pub br_pre_limit_peak: f32,
    /// BR master bus peak after the limiter.
    pub br_out_peak: f32,
    pub dj: crate::dj::DjStatus,
    /// A Library preview is playing.
    pub preview_playing: bool,
}

pub struct JamboxEngine {
    transport: Transport,
    bank: WaveBank,
    voices: VoicePool,
    fm: FmSynth,
    fm_enabled: bool,
    br: BrSynth,
    br_enabled: bool,
    clipper: ClipperSynth,
    clipper_enabled: bool,
    keys_host: KeysEngineHost,
    space: SpaceSpatializer,
    space_enabled: bool,
    drums: DrumKit,
    sequencer: Sequencer,
    repeats: RepeatRack,
    arp: Arpeggiator,
    kaoss: KaossMapper,
    /// Recorded SEQ Kaoss gestures — separate so live fingers cannot steal them.
    kaoss_seq: KaossMapper,
    kaoss_seq_mode: [u8; crate::kaoss::MAX_TOUCH_VOICES],

    voice_fx: Vec<FxUnit>,
    drum_fx: Vec<FxUnit>,
    drum_group_fx: FxUnit,
    bus_fx: FxUnit,
    punch: [PunchRack; PunchSource::COUNT],
    clip_fx: Vec<FxUnit>,
    clip_table: [[f32; TABLE_SIZE]; MAX_CLIPS],
    clip_baked: [bool; MAX_CLIPS],

    key_bus: Vec<f32>,
    key_bus_r: Vec<f32>,
    seq_key_bus: Vec<f32>,
    seq_key_bus_r: Vec<f32>,
    drum_bus: Vec<f32>,
    group_buf: Vec<f32>,
    group_buf_r: Vec<f32>,
    /// Live capture mixed onto the master before punch-in / bus FX.
    input_l: Vec<f32>,
    input_r: Vec<f32>,
    stereo_l: Vec<f32>,
    stereo_r: Vec<f32>,
    stereo_frames: usize,
    span_off: usize,
    seq_scratch: Vec<SeqEvent>,
    repeat_scratch: [RepeatEvent; MAX_REPEAT_EVENTS_PER_BLOCK],
    arp_scratch: [ArpEvent; MAX_ARP_EVENTS_PER_BLOCK],
    timeline: Vec<(u32, Command)>,

    tone: f32,
    level: f32,
    drum_level: f32,
    /// Mic / line gain. Starts at 0 so a hot USB mic cannot feedback until armed.
    input_level: f32,
    /// 0 = hard left, 0.5 = center, 1 = hard right. Kaoss FX PAN (output balance).
    sweep: f32,
    /// 0 = dual-mono keys, 1 = wavetable A/B split plus keyboard pan.
    stereo_width: f32,
    /// When set, the output callback copies capture and does not render.
    input_bypass: bool,
    clip_gain: [f32; MAX_CLIPS],
    attack_sec: f32,
    /// Global wavetable ADSR decay (all keys/clips share this for now).
    /// Future: per-target envelopes (bass vs melody) without changing stage math.
    decay_sec: f32,
    /// Global sustain level 0..1 (1 = no dip after attack — legacy AR shape).
    sustain_level: f32,
    release_sec: f32,
    vib_depth_semis: f32,
    vib_rate_hz: f32,
    vib_mod: f32,
    vib_always: f32,
    vib_phase: f64,
    tone_lfo_amount: f32,
    tone_lfo_rate_hz: f32,
    tone_lfo_phase: f64,
    bend_semis: f32,
    bend_target_semis: f32,
    /// Signed semitones a note glides across its release. 0 keeps the pitch.
    release_drift_semis: f32,
    clip_emit: EmitMode,
    kaoss_emit: EmitMode,
    arp_emit: EmitMode,
    /// Last arp pitch the engine actually sounded — released before the next step.
    arp_live: Option<(u8, u8)>,
    seq_cue_beep: bool,
    seq_cue_click: SeqCueClick,
    pub track_preview: crate::track_preview::TrackPreview,
    dj: crate::dj::DjMixer,
    seq_loop_cues: [SeqLoopCue; 8],
    status: EngineStatus,
}

/// Keys carry a stereo image (`key_bus` / `key_bus_r`); kit and mic punch run mono.
fn new_punch_racks(sr: f32) -> [PunchRack; PunchSource::COUNT] {
    std::array::from_fn(|i| {
        if i == PunchSource::Keys as usize || i == PunchSource::Seq as usize {
            PunchRack::new_stereo(sr)
        } else {
            PunchRack::new(sr)
        }
    })
}

/// Wet clip-insert tails — route SEQ slot onto the SEQ punch bus.
fn flush_clip_fx_tails(
    units: &mut [FxUnit],
    already: &[usize],
    already_n: usize,
    scratch: &mut [f32],
    live_l: &mut [f32],
    live_r: &mut [f32],
    seq_l: &mut [f32],
    seq_r: &mut [f32],
    n: usize,
) {
    for (slot, fx) in units.iter_mut().enumerate() {
        if already[..already_n].contains(&slot) || !fx.has_tail() {
            continue;
        }
        scratch[..n].iter_mut().for_each(|s| *s = 0.0);
        fx.process(&mut scratch[..n]);
        if slot == SEQ_CLIP_SLOT as usize {
            for j in 0..n {
                seq_l[j] += scratch[j];
                seq_r[j] += scratch[j];
            }
        } else {
            for j in 0..n {
                live_l[j] += scratch[j];
                live_r[j] += scratch[j];
            }
        }
    }
}

/// Keep wet insert tanks moving after the last voice in a group goes idle,
/// so a strum's delay / reverb can finish instead of getting chopped off.
fn flush_fx_tails(
    units: &mut [FxUnit],
    already: &[usize],
    already_n: usize,
    extra_skip: Option<usize>,
    scratch: &mut [f32],
    dest: &mut [f32],
    mut dest_r: Option<&mut [f32]>,
    n: usize,
) {
    for (i, fx) in units.iter_mut().enumerate() {
        if already[..already_n].contains(&i) || extra_skip == Some(i) {
            continue;
        }
        if !fx.has_tail() {
            continue;
        }
        scratch[..n].iter_mut().for_each(|s| *s = 0.0);
        fx.process(&mut scratch[..n]);
        for j in 0..n {
            dest[j] += scratch[j];
            if let Some(right) = dest_r.as_mut() {
                right[j] += scratch[j];
            }
        }
    }
}

/// Run a mono insert on the mid, restore the stereo side, and mix onto the key bus.
fn mix_group_fx(
    fx: Option<&mut FxUnit>,
    group_l: &mut [f32],
    group_r: &mut [f32],
    key_l: &mut [f32],
    key_r: &mut [f32],
    n: usize,
) {
    if let Some(fx) = fx {
        if !fx.params().is_bypassed() {
            for i in 0..n {
                let mid = 0.5 * (group_l[i] + group_r[i]);
                let side = 0.5 * (group_l[i] - group_r[i]);
                group_l[i] = mid;
                group_r[i] = side;
            }
            fx.process(&mut group_l[..n]);
            for i in 0..n {
                key_l[i] += group_l[i] + group_r[i];
                key_r[i] += group_l[i] - group_r[i];
            }
            return;
        }
    }
    for i in 0..n {
        key_l[i] += group_l[i];
        key_r[i] += group_r[i];
    }
}

mod apply;
mod render;

#[cfg(test)]
mod tests;

impl JamboxEngine {
    pub fn new(sample_rate: f64) -> Self {
        Self::with_bank(sample_rate, WaveBank::with_builtins())
    }

    /// Host thread: pass a preloaded wavetable bank (AKWF dir, etc.).
    pub fn with_bank(sample_rate: f64, bank: WaveBank) -> Self {
        let sr = sample_rate as f32;
        let voice_fx = (0..bank.len()).map(|_| FxUnit::new(sr)).collect();
        let drum_fx = (0..DRUM_MODEL_COUNT).map(|_| FxUnit::new(sr)).collect();
        Self {
            transport: Transport::new(sample_rate),
            bank,
            voices: VoicePool::new(),
            fm: FmSynth::new(),
            fm_enabled: false,
            br: BrSynth::new(sr),
            br_enabled: false,
            clipper: ClipperSynth::new(ClipperEngineId::Lofi),
            clipper_enabled: false,
            keys_host: KeysEngineHost::new(),
            space: SpaceSpatializer::new(sr),
            space_enabled: false,
            drums: DrumKit::new(sr),
            sequencer: Sequencer::new(),
            repeats: RepeatRack::new(),
            arp: Arpeggiator::new(),
            kaoss: KaossMapper::new(),
            kaoss_seq: KaossMapper::new(),
            kaoss_seq_mode: [0; crate::kaoss::MAX_TOUCH_VOICES],
            voice_fx,
            drum_fx,
            drum_group_fx: FxUnit::new(sr),
            bus_fx: FxUnit::new(sr),
            punch: new_punch_racks(sr),
            clip_fx: (0..MAX_CLIPS).map(|_| FxUnit::new(sr)).collect(),
            clip_table: [[0.0; TABLE_SIZE]; MAX_CLIPS],
            clip_baked: [false; MAX_CLIPS],
            key_bus: vec![0.0; MAX_BLOCK],
            key_bus_r: vec![0.0; MAX_BLOCK],
            seq_key_bus: vec![0.0; MAX_BLOCK],
            seq_key_bus_r: vec![0.0; MAX_BLOCK],
            drum_bus: vec![0.0; MAX_BLOCK],
            group_buf: vec![0.0; MAX_BLOCK],
            group_buf_r: vec![0.0; MAX_BLOCK],
            input_l: vec![0.0; MAX_BLOCK],
            input_r: vec![0.0; MAX_BLOCK],
            stereo_l: vec![0.0; MAX_BLOCK],
            stereo_r: vec![0.0; MAX_BLOCK],
            stereo_frames: 0,
            span_off: 0,
            seq_scratch: vec![
                SeqEvent {
                    frame: 0,
                    slot: 0,
                    kind: ClipEventKind::NoteOff {
                        channel: 0,
                        note: 0
                    },
                };
                MAX_BLOCK_COMMANDS
            ],
            repeat_scratch: [RepeatEvent {
                frame: 0,
                owner: 0,
                channel: 0,
                note: 0,
                velocity: 0,
            }; MAX_REPEAT_EVENTS_PER_BLOCK],
            arp_scratch: [ArpEvent {
                frame: 0,
                channel: 0,
                note: 0,
                velocity: 0,
                on: false,
            }; MAX_ARP_EVENTS_PER_BLOCK],
            timeline: Vec::with_capacity(
                MAX_BLOCK_COMMANDS * 2 + MAX_REPEAT_EVENTS_PER_BLOCK + MAX_ARP_EVENTS_PER_BLOCK,
            ),
            tone: 1.0,
            level: 1.0,
            drum_level: 1.0,
            input_level: 0.0,
            sweep: 0.5,
            stereo_width: 0.6,
            input_bypass: false,
            clip_gain: [1.0; MAX_CLIPS],
            attack_sec: 0.012,
            decay_sec: 0.080,
            sustain_level: 1.0,
            release_sec: 0.030,
            vib_depth_semis: 0.5,
            vib_rate_hz: 5.0,
            vib_mod: 0.0,
            vib_always: 0.0,
            vib_phase: 0.0,
            tone_lfo_amount: 0.0,
            tone_lfo_rate_hz: tone_lfo_hz_from_unit(0.5),
            tone_lfo_phase: 0.0,
            bend_semis: 0.0,
            bend_target_semis: 0.0,
            release_drift_semis: 0.0,
            clip_emit: EmitMode::Both,
            kaoss_emit: EmitMode::Local,
            arp_emit: EmitMode::Both,
            arp_live: None,
            seq_cue_beep: false,
            seq_cue_click: SeqCueClick::new(sr),
            track_preview: crate::track_preview::TrackPreview::default(),
            dj: crate::dj::DjMixer::new(sample_rate as f32),
            seq_loop_cues: [SeqLoopCue {
                slot: 0,
                frame: 0,
                accent: true,
            }; 8],
            status: EngineStatus::default(),
        }
    }

    pub fn transport(&self) -> &Transport {
        &self.transport
    }

    pub fn bank(&self) -> &WaveBank {
        &self.bank
    }

    /// Host-thread access for loading wavetables / clips. Never call from audio.
    pub fn bank_mut(&mut self) -> &mut WaveBank {
        &mut self.bank
    }

    pub fn sequencer_mut(&mut self) -> &mut Sequencer {
        &mut self.sequencer
    }

    fn apply_released(&mut self, released: &[SeqEvent]) {
        for ev in released {
            match ev.kind {
                ClipEventKind::NoteOff { channel, note } => {
                    self.voices.note_off_recorded(channel, note);
                    self.fm.note_off_recorded(channel, note);
                }
                ClipEventKind::TouchUp { owner } => {
                    self.clip_touch_up(owner as u32, ev.slot as u8);
                }
                _ => {}
            }
        }
    }

    /// Audio-thread clip pointer swap. Bakes a locked voice without allocating.
    pub fn apply_clip_update(
        &mut self,
        slot: usize,
        clip: Option<Box<Clip>>,
        mode: Option<LaunchMode>,
        tone: Option<f32>,
        voice: Option<ClipVoice>,
    ) -> Option<Box<Clip>> {
        let slot = slot.min(MAX_CLIPS - 1);
        if let Some(mode) = mode {
            if let Some(s) = self.sequencer.slot_mut(slot) {
                s.set_mode(mode);
            }
        }
        if let Some(voice) = voice {
            if let Some(s) = self.sequencer.slot_mut(slot) {
                s.set_voice(voice);
            }
            if voice.locked {
                self.bank.blend_pair(
                    voice.morph_a as usize,
                    voice.morph_b as usize,
                    voice.morph,
                    &mut self.clip_table[slot],
                );
                self.clip_baked[slot] = true;
                if let Some(fx) = self.clip_fx.get_mut(slot) {
                    fx.set_params(voice.fx_params());
                }
            } else {
                self.clip_baked[slot] = false;
            }
        } else if let Some(tone) = tone {
            if let Some(s) = self.sequencer.slot_mut(slot) {
                s.set_playback_tone(tone);
            }
        } else if clip.is_none() {
            if let Some(s) = self.sequencer.slot_mut(slot) {
                s.set_voice(ClipVoice::default());
            }
            self.clip_baked[slot] = false;
            if let Some(fx) = self.clip_fx.get_mut(slot) {
                fx.set_params(FxParams::default());
                fx.reset();
            }
        }
        // The old clip's open notes would never see their note-off once it is gone.
        let mut released = [SeqEvent {
            frame: 0,
            slot: 0,
            kind: ClipEventKind::NoteOff {
                channel: 0,
                note: 0,
            },
        }; MAX_SLOT_RELEASES];
        let n = self.sequencer.release_held(slot, &mut released);
        self.apply_released(&released[..n]);
        self.sequencer
            .slot_mut(slot)
            .and_then(|s| s.swap_boxed(clip))
    }

    pub fn status(&self) -> EngineStatus {
        self.status
    }

    pub fn active_touches(&self) -> usize {
        self.kaoss.active_count()
    }

    pub fn clip_emit(&self) -> EmitMode {
        self.clip_emit
    }

    pub fn kaoss_emit(&self) -> EmitMode {
        self.kaoss_emit
    }

    pub fn arp_emit(&self) -> EmitMode {
        self.arp_emit
    }

    /// Make sure there is one FX insert per wavetable. Host thread (allocates).
    pub fn sync_fx_slots(&mut self) {
        let sr = self.transport.sample_rate() as f32;
        while self.voice_fx.len() < self.bank.len() {
            self.voice_fx.push(FxUnit::new(sr));
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        if (sample_rate - self.transport.sample_rate()).abs() < 1.0 {
            return;
        }
        self.transport.set_sample_rate(sample_rate);
        let sr = sample_rate as f32;
        self.drums.set_sample_rate(sr);
        for fx in self
            .voice_fx
            .iter_mut()
            .chain(self.drum_fx.iter_mut())
            .chain(self.clip_fx.iter_mut())
        {
            let params = fx.params();
            *fx = FxUnit::new(sr);
            fx.set_params(params);
        }
        let group = self.drum_group_fx.params();
        self.drum_group_fx = FxUnit::new(sr);
        self.drum_group_fx.set_params(group);
        let bus = self.bus_fx.params();
        self.bus_fx = FxUnit::new(sr);
        self.bus_fx.set_params(bus);
        let punch_amounts: [[f32; PUNCH_PAD_COUNT]; PunchSource::COUNT] =
            std::array::from_fn(|src| std::array::from_fn(|i| self.punch[src].amount(i as u8)));
        let punch_prio = self.punch[0].buffer_prio();
        let punch_rpt_mode = self.punch[0].rpt_mode();
        let punch_grid = self.punch[0].grid_mode();
        let punch_dry = self.punch[0].dry();
        self.punch = new_punch_racks(sr);
        for rack in &mut self.punch {
            rack.set_buffer_prio(punch_prio);
            rack.set_rpt_mode(punch_rpt_mode);
            rack.set_grid_mode(punch_grid);
            rack.set_dry(punch_dry);
        }
        for (src, amounts) in punch_amounts.iter().enumerate() {
            for (i, amount) in amounts.iter().enumerate() {
                self.punch[src].set_amount(i as u8, *amount);
            }
        }
        let space_on = self.space_enabled;
        let space_params = self.space.params();
        self.space = SpaceSpatializer::new(sr);
        self.space.set_params(space_params);
        self.space.set_enabled(space_on);
        self.dj.set_sample_rate(sr);
        self.voices.silence();
        self.fm.silence();
        self.clipper.silence();
        self.drums.silence();
    }

    pub fn clipper(&self) -> &ClipperSynth {
        &self.clipper
    }

    pub fn keys_backend(&self) -> KeysBackend {
        self.keys_host.backend()
    }

    /// Swap a DJ deck's track (pointer move only). The previous track comes
    /// back so the host can free it off the audio thread.
    pub fn set_dj_track(
        &mut self,
        deck: usize,
        track: Option<std::sync::Arc<crate::dj::DjTrack>>,
        track_id: u32,
    ) -> Option<std::sync::Arc<crate::dj::DjTrack>> {
        self.dj.set_track(deck, track, track_id)
    }

    pub fn dj(&self) -> &crate::dj::DjMixer {
        &self.dj
    }

    fn punch_src(&mut self, source: u8) -> &mut PunchRack {
        let index = (source as usize).min(PunchSource::COUNT - 1);
        &mut self.punch[index]
    }

    pub fn fx_params(&self, target: FxTarget) -> FxParams {
        match target {
            FxTarget::Voice(i) => self
                .voice_fx
                .get(i as usize)
                .map(|f| f.params())
                .unwrap_or_default(),
            FxTarget::Drum(i) => self
                .drum_fx
                .get(i as usize)
                .map(|f| f.params())
                .unwrap_or_default(),
            FxTarget::DrumGroup => self.drum_group_fx.params(),
            FxTarget::Bus => self.bus_fx.params(),
            FxTarget::Clip(i) => self
                .clip_fx
                .get(i as usize)
                .map(|f| f.params())
                .unwrap_or_default(),
        }
    }

    /// Stereo mix written by the last [`Self::render`] (same length as `out`).
    pub fn last_stereo(&self) -> (&[f32], &[f32]) {
        let n = self.stereo_frames.min(self.stereo_l.len());
        (&self.stereo_l[..n], &self.stereo_r[..n])
    }
    /// Copy a stereo capture block for the next [`Self::render`]. Silence when empty.
    /// Mono hosts can call [`Self::set_input_block`], which duplicates to both sides.
    pub fn set_input_stereo(&mut self, left: &[f32], right: &[f32]) {
        let n = left.len().min(right.len()).min(MAX_BLOCK);
        if n > 0 {
            self.input_l[..n].copy_from_slice(&left[..n]);
            self.input_r[..n].copy_from_slice(&right[..n]);
        }
        if n < MAX_BLOCK {
            self.input_l[n..].fill(0.0);
            self.input_r[n..].fill(0.0);
        }
    }

    /// Copy a mono capture block (duplicated to L and R) for the next [`Self::render`].
    pub fn set_input_block(&mut self, mono: &[f32]) {
        self.set_input_stereo(mono, mono);
    }

    pub fn input_bypass(&self) -> bool {
        self.input_bypass
    }

    pub fn punch_dry(&self) -> bool {
        self.punch[0].dry()
    }
    pub fn input_level(&self) -> f32 {
        self.input_level
    }

    /// Apply coalesced XY updates. Only active gestures move; a lift already
    /// processed in this block wins because `KaossMapper::follow` is idle then.
    ///
    /// Brightness / morph / vibrato come from UI `synth` commands for the active
    /// Kaoss program — this path only retunes pitch from X.
    pub fn sync_touches(&mut self, touches: &[LatestTouch]) {
        for touch in touches {
            let touch = touch.clamp();
            let delta = self
                .kaoss
                .follow(touch.owner, touch.x, touch.y, touch.velocity);
            self.apply_touch_delta(delta);
        }
    }
    /// Drum macros, for status / UI mirroring.
    pub fn drum_macros(&self) -> DrumMacros {
        self.drums.macros()
    }

    pub fn drum_macros_for(&self, model: DrumModel) -> DrumMacros {
        self.drums.macros_for(model)
    }

    pub fn drum_aftertouch(&self, model: DrumModel) -> f32 {
        self.drums.aftertouch(model)
    }

    /// Clip slot mode, for status / UI mirroring.
    pub fn clip_mode(&self, slot: usize) -> Option<LaunchMode> {
        self.sequencer.slot(slot).map(|s| s.mode())
    }
}
