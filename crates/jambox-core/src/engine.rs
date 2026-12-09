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
    /// Raw LFO motion −1..1 or 0..1 for UI meters.
    pub lfo_display: [f32; crate::lfo::LFO_COUNT],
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
    lfo: crate::lfo::LfoBank,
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

impl JamboxEngine {
    pub fn new(sample_rate: f64) -> Self {
        Self::with_bank(sample_rate, WaveBank::with_builtins())
    }

    /// Host thread: pass a preloaded wavetable bank (AKWF dir, etc.).
    pub fn with_bank(sample_rate: f64, bank: WaveBank) -> Self {
        let sr = sample_rate as f32;
        let voice_fx = (0..bank.len()).map(|_| FxUnit::new(sr)).collect();
        let drum_fx = (0..DRUM_MODEL_COUNT).map(|_| FxUnit::new(sr)).collect();
        let mut eng = Self {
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
            lfo: crate::lfo::LfoBank::new(),
            status: EngineStatus::default(),
        };
        eng.lfo_seed_bases_from_engine();
        eng.push_lfo_effective();
        eng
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

    /// Render one block. Allocation-free: every buffer was sized in `new`.
    pub fn render(
        &mut self,
        out: &mut [f32],
        commands: &[ScheduledCommand],
        midi_out: &mut MidiOutSink,
    ) {
        let frames = out.len().min(MAX_BLOCK);
        let out = &mut out[..frames];
        out.iter_mut().for_each(|s| *s = 0.0);
        self.stereo_l[..frames].fill(0.0);
        self.stereo_r[..frames].fill(0.0);
        midi_out.clear();
        if frames == 0 {
            return;
        }

        let dt = frames as f32 / self.transport.sample_rate() as f32;
        self.lfo
            .tick(dt, self.transport.bpm() as f32);
        self.push_lfo_effective();

        let block_start = self.transport.position();
        self.timeline.clear();

        for cmd in commands.iter().take(MAX_BLOCK_COMMANDS) {
            self.timeline
                .push((cmd.frame.min(frames as u32 - 1), cmd.command));
        }

        if self.transport.running() {
            let (n, cue_n) = self.sequencer.collect(
                &self.transport,
                block_start,
                frames as u32,
                &mut self.seq_scratch,
                Some(&mut self.seq_loop_cues),
            );
            if self.seq_cue_beep {
                for cue in self.seq_loop_cues.iter().take(cue_n) {
                    if cue.slot == SEQ_CLIP_SLOT as usize {
                        self.timeline.push((
                            cue.frame.min(frames as u32 - 1),
                            Command::SeqCueClick { accent: cue.accent },
                        ));
                    }
                }
            }
            for i in 0..n {
                let ev = self.seq_scratch[i];
                let frame = ev.frame.min(frames as u32 - 1);
                let (command, midi) = match ev.kind {
                    ClipEventKind::NoteOn {
                        channel,
                        note,
                        velocity,
                    } => (
                        Command::ClipNoteOn {
                            channel,
                            note,
                            velocity,
                            slot: ev.slot as u8,
                        },
                        Some(MidiEvent::NoteOn {
                            channel,
                            note,
                            velocity,
                        }),
                    ),
                    ClipEventKind::NoteOff { channel, note } => (
                        Command::ClipNoteOff { channel, note },
                        Some(MidiEvent::NoteOff {
                            channel,
                            note,
                            velocity: 0,
                        }),
                    ),
                    ClipEventKind::TouchDown { owner, x, y, mode } => (
                        Command::ClipTouchDown {
                            owner: owner as u32,
                            x,
                            y,
                            slot: ev.slot as u8,
                            mode,
                        },
                        None,
                    ),
                    ClipEventKind::TouchMove { owner, x, y } => (
                        Command::ClipTouchMove {
                            owner: owner as u32,
                            x,
                            y,
                            slot: ev.slot as u8,
                        },
                        None,
                    ),
                    ClipEventKind::TouchUp { owner } => (
                        Command::ClipTouchUp {
                            owner: owner as u32,
                            slot: ev.slot as u8,
                        },
                        None,
                    ),
                };
                if self.clip_emit.includes_local() {
                    self.timeline.push((frame, command));
                }
                if self.clip_emit.includes_usb() {
                    if let Some(midi) = midi {
                        midi_out.push(frame, midi);
                    }
                }
            }

            let repeat_count = self.repeats.collect(
                &self.transport,
                block_start,
                frames as u32,
                &mut self.repeat_scratch,
            );
            for event in self.repeat_scratch.iter().take(repeat_count) {
                self.timeline.push((
                    event.frame.min(frames as u32 - 1),
                    Command::RepeatHit {
                        owner: event.owner,
                        channel: event.channel,
                        note: event.note,
                        velocity: event.velocity,
                    },
                ));
            }

            let arp_count = self.arp.collect(
                &self.transport,
                block_start,
                frames as u32,
                &mut self.arp_scratch,
            );
            for event in self.arp_scratch.iter().take(arp_count) {
                self.timeline.push((
                    event.frame.min(frames as u32 - 1),
                    Command::ArpVoice {
                        channel: event.channel,
                        note: event.note,
                        velocity: event.velocity,
                        on: event.on,
                    },
                ));
            }
        }

        self.timeline.sort_by_key(|(frame, _)| *frame);

        // Walk the block, splitting at every event frame.
        let mut cursor = 0usize;
        let mut next = 0usize;
        while cursor < frames {
            let boundary = self
                .timeline
                .get(next)
                .map(|(f, _)| (*f as usize).min(frames))
                .unwrap_or(frames);

            if boundary > cursor {
                self.span_off = cursor;
                self.render_span(&mut out[cursor..boundary]);
                cursor = boundary;
            }

            while next < self.timeline.len()
                && (self.timeline[next].0 as usize).min(frames) <= cursor
            {
                let command = self.timeline[next].1;
                let absolute_frame = block_start.saturating_add(cursor as u64);
                self.apply(command, absolute_frame, cursor as u32, midi_out);
                next += 1;
            }

            if next >= self.timeline.len() && cursor < frames {
                self.span_off = cursor;
                self.render_span(&mut out[cursor..frames]);
                cursor = frames;
            }
        }

        self.transport.advance(frames as u64);
        self.stereo_frames = frames;

        let peak = self.stereo_l[..frames]
            .iter()
            .chain(self.stereo_r[..frames].iter())
            .fold(0.0f32, |m, v| m.max(v.abs()));
        let (br_pre, br_out) = if self.br_enabled || self.br.active_count() > 0 {
            self.br.meter_peaks()
        } else {
            (0.0, 0.0)
        };
        self.status = EngineStatus {
            position: self.transport.position(),
            bpm: self.transport.bpm() as f32,
            active_voices: (self.voices.active_count()
                + self.clipper.active_count()
                + self.fm.active_count()
                + self.br.active_count()) as u16,
            active_drums: self.drums.active_count() as u16,
            active_repeats: self.repeats.active_count() as u16,
            playing_clips: self.sequencer.playing_count() as u16,
            peak,
            br_pre_limit_peak: br_pre,
            br_out_peak: br_out,
            dj: self.dj.status(),
            preview_playing: self.track_preview.is_playing(),
            arp_enabled: self.arp.enabled(),
            arp_latched: self.arp.latched(),
            arp_root: self.arp.root(),
            arp_step: self.arp.cursor(),
            arp_len: self.arp.step_len(),
            arp_steps: {
                let mut steps = [0i8; crate::arp::MAX_ARP_STEPS];
                let live = self.arp.steps();
                steps[..live.len()].copy_from_slice(live);
                steps
            },
            lfo_display: self.lfo.display,
        };
    }

    /// Stereo mix written by the last [`Self::render`] (same length as `out`).
    pub fn last_stereo(&self) -> (&[f32], &[f32]) {
        let n = self.stereo_frames.min(self.stereo_l.len());
        (&self.stereo_l[..n], &self.stereo_r[..n])
    }

    /// Render one span with the current parameter set. No events happen inside.
    fn render_span(&mut self, out: &mut [f32]) {
        let n = out.len();
        if n == 0 {
            return;
        }
        let Self {
            transport,
            bank,
            voices,
            fm,
            fm_enabled,
            drums,
            sequencer,
            voice_fx,
            drum_fx,
            drum_group_fx,
            bus_fx,
            punch,
            clip_fx,
            clip_table,
            clip_baked,
            key_bus,
            key_bus_r,
            ref mut seq_key_bus,
            ref mut seq_key_bus_r,
            drum_bus,
            group_buf,
            group_buf_r,
            input_l,
            input_r,
            stereo_l,
            stereo_r,
            span_off,
            tone,
            level,
            drum_level,
            input_level,
            sweep,
            stereo_width,
            clip_gain,
            attack_sec,
            decay_sec,
            sustain_level,
            release_sec,
            vib_depth_semis,
            vib_rate_hz,
            vib_mod,
            vib_always,
            vib_phase,
            tone_lfo_amount,
            tone_lfo_rate_hz,
            tone_lfo_phase,
            bend_semis,
            bend_target_semis,
            release_drift_semis,
            ..
        } = self;

        let sr = transport.sample_rate() as f32;
        key_bus[..n].iter_mut().for_each(|s| *s = 0.0);
        key_bus_r[..n].iter_mut().for_each(|s| *s = 0.0);
        seq_key_bus[..n].iter_mut().for_each(|s| *s = 0.0);
        seq_key_bus_r[..n].iter_mut().for_each(|s| *s = 0.0);
        drum_bus[..n].iter_mut().for_each(|s| *s = 0.0);

        // Wheel or screen — whichever asks for more, matching Python `max(_mod, _vib_always)`.
        let vib_amt = (*vib_mod).max(*vib_always);
        let mut vib = 0.0f32;
        if vib_amt > 0.01 && *vib_depth_semis > 0.001 {
            *vib_phase += std::f64::consts::TAU * *vib_rate_hz as f64 * n as f64 / sr as f64;
            if *vib_phase > std::f64::consts::TAU {
                *vib_phase %= std::f64::consts::TAU;
            }
            vib = (*vib_phase).sin() as f32 * *vib_depth_semis * vib_amt;
        }

        let dt = n as f32 / sr.max(8000.0);
        *bend_semis = crate::kaoss::slew_bend(*bend_semis, *bend_target_semis, dt);
        let wheel_mul = 2f32.powf(*bend_semis / 12.0);
        let pitch_mul = 2f32.powf((*bend_semis + vib) / 12.0);
        bank.rebuild_morph();
        let ctx = VoiceContext {
            sample_rate: sr,
            pitch_mul,
            wheel_mul,
            release_drift_semis: *release_drift_semis,
            bend_slew_dt: dt,
            attack_sec: *attack_sec,
            decay_sec: *decay_sec,
            sustain_level: *sustain_level,
            release_sec: *release_sec,
            live_gain: *level,
            clip_gains: *clip_gain,
            live_tone: *tone,
            tone_lfo_amount: *tone_lfo_amount,
            tone_lfo_rate_hz: *tone_lfo_rate_hz,
            tone_lfo_phase: *tone_lfo_phase,
            stereo_width: *stereo_width,
            morph: bank.morph_pair().2,
        };
        if *tone_lfo_amount > 0.01 {
            *tone_lfo_phase +=
                std::f64::consts::TAU * *tone_lfo_rate_hz as f64 * n as f64 / sr as f64;
            if *tone_lfo_phase > std::f64::consts::TAU {
                *tone_lfo_phase %= std::f64::consts::TAU;
            }
        }

        drums.set_mix_gains(*drum_level, *clip_gain);

        // Live keys: one FX insert per wavetable group.
        let mut groups = [0usize; MAX_VOICES];
        let group_count = voices.active_groups(&mut groups);
        let (morph_a, morph_b, _) = bank.morph_pair();
        for &group in groups.iter().take(group_count) {
            group_buf[..n].iter_mut().for_each(|s| *s = 0.0);
            group_buf_r[..n].iter_mut().for_each(|s| *s = 0.0);
            let table = bank.table_for_live_group(group);
            let (table_a, table_b) = if group == morph_a || group == morph_b {
                (bank.table(morph_a), bank.table(morph_b))
            } else {
                (table, table)
            };
            voices.render_live_stereo(
                group,
                table,
                table_a,
                table_b,
                &mut group_buf[..n],
                &mut group_buf_r[..n],
                ctx,
            );
            mix_group_fx(
                voice_fx.get_mut(group),
                &mut group_buf[..n],
                &mut group_buf_r[..n],
                key_bus,
                key_bus_r,
                n,
            );
        }

        // Recorded pads / SEQ: baked table + insert when locked, else live morph.
        let mut slots = [0usize; MAX_VOICES];
        let slot_count = voices.active_clip_slots(&mut slots);
        let mut used_clip_fx = [0usize; MAX_VOICES];
        let mut used_clip_fx_n = 0;
        let mut unlocked_voice_fx = None;
        for &slot in slots.iter().take(slot_count) {
            group_buf[..n].iter_mut().for_each(|s| *s = 0.0);
            group_buf_r[..n].iter_mut().for_each(|s| *s = 0.0);
            let locked = clip_baked[slot]
                && sequencer
                    .slot(slot)
                    .map(|s| s.voice().locked)
                    .unwrap_or(false);
            let (table, table_a, table_b) = if locked {
                let t = &clip_table[slot];
                (t, t, t)
            } else {
                (bank.morph_table(), bank.table(morph_a), bank.table(morph_b))
            };
            voices.render_clip_stereo(
                slot,
                table,
                table_a,
                table_b,
                &mut group_buf[..n],
                &mut group_buf_r[..n],
                ctx,
            );
            let seq_clip = slot == SEQ_CLIP_SLOT as usize;
            let fx = if locked || seq_clip {
                used_clip_fx[used_clip_fx_n] = slot;
                used_clip_fx_n += 1;
                clip_fx.get_mut(slot)
            } else {
                unlocked_voice_fx = Some(bank.nearer_index());
                voice_fx.get_mut(bank.nearer_index())
            };
            let (dest_l, dest_r) = if seq_clip {
                (&mut seq_key_bus[..n], &mut seq_key_bus_r[..n])
            } else {
                (&mut key_bus[..n], &mut key_bus_r[..n])
            };
            mix_group_fx(
                fx,
                &mut group_buf[..n],
                &mut group_buf_r[..n],
                dest_l,
                dest_r,
                n,
            );
        }
        flush_fx_tails(
            voice_fx,
            &groups,
            group_count,
            unlocked_voice_fx,
            group_buf,
            key_bus,
            Some(key_bus_r),
            n,
        );
        flush_clip_fx_tails(
            clip_fx,
            &used_clip_fx,
            used_clip_fx_n,
            group_buf,
            key_bus,
            key_bus_r,
            seq_key_bus,
            seq_key_bus_r,
            n,
        );

        if *fm_enabled || fm.active_count() > 0 {
            group_buf[..n].iter_mut().for_each(|s| *s = 0.0);
            group_buf_r[..n].iter_mut().for_each(|s| *s = 0.0);
            fm.render_split_stereo(&mut group_buf[..n], &mut group_buf_r[..n], &mut [], ctx);
            for i in 0..n {
                key_bus[i] += group_buf[i];
                key_bus_r[i] += group_buf_r[i];
            }
        }

        if self.br_enabled || self.br.active_count() > 0 {
            group_buf[..n].iter_mut().for_each(|s| *s = 0.0);
            group_buf_r[..n].iter_mut().for_each(|s| *s = 0.0);
            self.br
                .render_split_stereo(&mut group_buf[..n], &mut group_buf_r[..n], ctx);
            for i in 0..n {
                key_bus[i] += group_buf[i];
                key_bus_r[i] += group_buf_r[i];
            }
        }

        if self.clipper_enabled || self.clipper.active_count() > 0 {
            self.clipper.render_stereo(
                &mut key_bus[..n],
                &mut key_bus_r[..n],
                ctx,
            );
        }

        // Drums: per-model insert, then the shared kit bus.
        let mut models = [0usize; MAX_DRUM_HITS];
        let model_count = drums.active_models(&mut models);
        for &model_idx in models.iter().take(model_count) {
            group_buf[..n].iter_mut().for_each(|s| *s = 0.0);
            drums.render_model(DrumModel::from_index(model_idx), &mut group_buf[..n]);
            for s in group_buf[..n].iter_mut() {
                *s *= DRUM_BUS_GAIN;
            }
            if let Some(fx) = drum_fx.get_mut(model_idx) {
                if !fx.params().is_bypassed() {
                    fx.process(&mut group_buf[..n]);
                }
            }
            for i in 0..n {
                drum_bus[i] += group_buf[i];
            }
        }
        flush_fx_tails(
            drum_fx,
            &models,
            model_count,
            None,
            group_buf,
            drum_bus,
            None,
            n,
        );
        if !drum_group_fx.params().is_bypassed() {
            drum_group_fx.process(&mut drum_bus[..n]);
        }

        // Keys, kit, and mic each have their own punch buffer.
        let bpm = transport.bpm() as f32;
        punch[PunchSource::Keys as usize].process_stereo(
            &mut key_bus[..n],
            &mut key_bus_r[..n],
            bpm,
        );
        punch[PunchSource::Seq as usize].process_stereo(
            &mut seq_key_bus[..n],
            &mut seq_key_bus_r[..n],
            bpm,
        );
        for i in 0..n {
            key_bus[i] += seq_key_bus[i];
            key_bus_r[i] += seq_key_bus_r[i];
        }
        if self.space.active() {
            self.space
                .process_stereo(&mut key_bus[..n], &mut key_bus_r[..n]);
        }
        punch[PunchSource::Drums as usize].process(&mut drum_bus[..n], bpm);
        let input_gain = *input_level;
        let off = *span_off;
        for i in 0..n {
            let idx = off + i;
            let il = input_l.get(idx).copied().unwrap_or(0.0) * input_gain;
            let ir = input_r.get(idx).copied().unwrap_or(0.0) * input_gain;
            group_buf[i] = 0.5 * (il + ir);
            if idx < stereo_l.len() {
                stereo_l[idx] = il;
                stereo_r[idx] = ir;
            }
        }
        punch[PunchSource::Mic as usize].process(&mut group_buf[..n], bpm);
        let mic_idle = punch[PunchSource::Mic as usize].is_idle();
        for i in 0..n {
            let idx = off + i;
            let kd_l = key_bus[i] + drum_bus[i];
            let kd_r = key_bus_r[i] + drum_bus[i];
            let (ml, mr) = if mic_idle && idx < stereo_l.len() {
                (stereo_l[idx], stereo_r[idx])
            } else {
                (group_buf[i], group_buf[i])
            };
            if idx < stereo_l.len() {
                stereo_l[idx] = kd_l + ml;
                stereo_r[idx] = kd_r + mr;
            }
            out[i] = 0.5 * (kd_l + kd_r) + group_buf[i];
        }
        // Punch first (freeze / RPT / TAPE / filters), then the bus insert so
        // delay / reverb / flange and SEND wet the loop instead of being
        // overwritten when GRAB is locked. Bus FX runs on mid; side is restored
        // so a dry stereo capture keeps its image.
        let send = punch
            .iter()
            .map(|rack| rack.send_amount())
            .fold(0.0f32, f32::max);
        let saved_bus = if send > 0.001 {
            let mut boosted = bus_fx.params();
            let saved = boosted;
            boosted.delay_mix = boost_send_mix(boosted.delay_mix, send);
            boosted.reverb_mix = boost_send_mix(boosted.reverb_mix, send);
            boosted.flanger_mix = boost_send_mix(boosted.flanger_mix, send);
            boosted.chorus_mix = boost_send_mix(boosted.chorus_mix, send);
            boosted.phaser_mix = boost_send_mix(boosted.phaser_mix, send);
            bus_fx.set_params(boosted);
            Some(saved)
        } else {
            None
        };
        for i in 0..n {
            let idx = off + i;
            group_buf[i] = 0.5
                * (stereo_l.get(idx).copied().unwrap_or(0.0)
                    + stereo_r.get(idx).copied().unwrap_or(0.0));
        }
        if !bus_fx.params().is_bypassed() {
            bus_fx.process(&mut group_buf[..n]);
        }
        if let Some(saved) = saved_bus {
            bus_fx.set_params(saved);
        }

        let (gain_l, gain_r) = crate::mix::sweep_gains(*sweep);
        for i in 0..n {
            let idx = off + i;
            let side = 0.5
                * (stereo_l.get(idx).copied().unwrap_or(0.0)
                    - stereo_r.get(idx).copied().unwrap_or(0.0));
            let l = ((group_buf[i] + side) * gain_l * OUTPUT_MAKEUP).tanh() * 0.97;
            let r = ((group_buf[i] - side) * gain_r * OUTPUT_MAKEUP).tanh() * 0.97;
            if idx < stereo_l.len() {
                stereo_l[idx] = l;
                stereo_r[idx] = r;
            }
            out[i] = 0.5 * (l + r);
        }
        // Cue + Library preview must hit stereo_l/r — the audio callback plays
        // last_stereo(), not the mono `out` scratch.
        group_buf[..n].fill(0.0);
        self.seq_cue_click.mix_span(&mut group_buf[..n], off);
        self.track_preview.mix(&mut group_buf[..n]);
        for i in 0..n {
            let add = group_buf[i];
            if add == 0.0 {
                continue;
            }
            out[i] += add;
            let idx = off + i;
            if idx < stereo_l.len() {
                stereo_l[idx] += add;
                stereo_r[idx] += add;
            }
        }
        // DJ decks sit after the master bus like the preview: no synth FX on them.
        let end = (off + n).min(stereo_l.len()).min(stereo_r.len());
        if off < end {
            let dj_live = !self.dj.is_idle();
            self.dj
                .render(&mut stereo_l[off..end], &mut stereo_r[off..end]);
            if dj_live {
                for (i, o) in out.iter_mut().enumerate().take(end - off) {
                    *o = 0.5 * (stereo_l[off + i] + stereo_r[off + i]);
                }
            }
        }
    }

    fn apply(
        &mut self,
        command: Command,
        absolute_frame: u64,
        relative_frame: u32,
        midi_out: &mut MidiOutSink,
    ) {
        match command {
            Command::NoteOn {
                channel,
                note,
                velocity,
            } => {
                // Capture off (latched leave / OVER): play live notes; arp keeps running.
                if self.arp.enabled() && self.arp.capturing() && channel != DRUM_CHANNEL {
                    if velocity == 0 {
                        if let Some((ch, n)) = self.arp.note_off(note) {
                            self.apply_arp_voice(ch, n, 0, false, relative_frame, midi_out);
                        }
                    } else if self.arp.note_on(note, velocity, channel, absolute_frame) {
                        let step = self
                            .transport
                            .ticks_to_samples(self.arp.division().ticks())
                            .round()
                            .max(1.0) as u64;
                        if let Some((ch, n, vel)) = self.arp.take_attack(absolute_frame, step) {
                            self.apply_arp_voice(ch, n, vel, true, relative_frame, midi_out);
                        }
                    }
                } else {
                    self.sound_on(channel, note, velocity, MixSource::Live);
                }
            }
            Command::NoteOff { channel, note } => {
                if channel == DRUM_CHANNEL {
                    self.drums.set_aftertouch(drum_model_for_note(note), 0.0);
                } else if self.arp.enabled() && self.arp.capturing() {
                    if let Some((ch, n)) = self.arp.note_off(note) {
                        self.apply_arp_voice(ch, n, 0, false, relative_frame, midi_out);
                    }
                } else {
                    self.release_keyed_note(channel, note);
                }
            }
            Command::ClipNoteOn {
                channel,
                note,
                velocity,
                slot,
            } => {
                let mix = MixSource::seq_family(slot as usize, channel);
                let tone = self
                    .sequencer
                    .slot(slot as usize)
                    .map(|s| s.playback_tone())
                    .unwrap_or(1.0);
                if velocity == 0 {
                    self.voices.note_off_recorded(channel, note);
                    self.fm.note_off_recorded(channel, note);
                } else if channel == DRUM_CHANNEL {
                    self.drums
                        .trigger_mix(drum_model_for_note(note), velocity, mix);
                } else if self
                    .sequencer
                    .slot(slot as usize)
                    .map(|s| s.voice().fm)
                    .unwrap_or(false)
                {
                    self.fm
                        .note_on_recorded(channel, note, velocity, tone, mix);
                } else {
                    // Wavetable clips ignore live fm_enable so a FOLLOW take is stable.
                    let group = self.bank.nearer_index();
                    let drift_semis = self
                        .sequencer
                        .slot(slot as usize)
                        .and_then(|s| s.playback_drift())
                        .map(crate::voice::release_drift_semis);
                    self.voices.note_on_recorded(
                        channel,
                        note,
                        velocity,
                        group,
                        tone,
                        mix,
                        drift_semis,
                    );
                }
            }
            Command::ClipNoteOff { channel, note } => {
                if channel != DRUM_CHANNEL {
                    self.voices.note_off_recorded(channel, note);
                    self.fm.note_off_recorded(channel, note);
                }
            }
            Command::SetLfo {
                index,
                enabled,
                shape,
                rate_mode,
                rate,
                depth,
                phase,
                bipolar,
                retrigger,
            } => {
                use crate::lfo::{LfoRateMode, LfoRetrigger, LfoShape, LfoSpec, LFO_COUNT};
                let i = index as usize;
                if i < LFO_COUNT {
                    let mut spec = self.lfo.specs[i];
                    spec.enabled = enabled;
                    spec.shape = LfoShape::from_u8(shape);
                    spec.rate_mode = if rate_mode != 0 {
                        LfoRateMode::Sync
                    } else {
                        LfoRateMode::Free
                    };
                    spec.rate = rate;
                    spec.depth = depth.clamp(0.0, 1.0);
                    spec.phase = phase.clamp(0.0, 1.0);
                    spec.bipolar = bipolar;
                    spec.retrigger = if retrigger {
                        LfoRetrigger::Note
                    } else {
                        LfoRetrigger::Free
                    };
                    self.lfo.set_spec(i, spec);
                }
            }
            Command::SetLfoRoute {
                lfo,
                slot,
                dest,
                amount,
            } => {
                if let Some(d) = crate::lfo::ModDest::from_u16(dest) {
                    self.lfo
                        .set_route(lfo as usize, slot as usize, d, amount);
                    self.push_lfo_effective();
                }
            }
            Command::ClearLfoRoute { lfo, slot } => {
                self.lfo.clear_route(lfo as usize, slot as usize);
                self.push_lfo_effective();
            }
            Command::Dj(command) => self.dj.apply(command),
            Command::SeqCueClick { accent } => {
                self.seq_cue_click
                    .trigger_in_block(relative_frame, accent);
            }
            Command::AllNotesOff => {
                self.voices.all_notes_off();
                self.fm.all_notes_off();
                self.repeats.stop_all();
                if let Some((ch, n)) = self.arp.panic() {
                    self.apply_arp_voice(ch, n, 0, false, relative_frame, midi_out);
                }
                self.arp_live = None;
                self.release_kaoss();
            }
            Command::Panic => {
                self.voices.silence();
                self.fm.silence();
                self.drums.silence();
                self.repeats.stop_all();
                let _ = self.arp.panic();
                self.arp_live = None;
                self.release_kaoss();
                let mut flush = [SeqEvent {
                    frame: 0,
                    slot: 0,
                    kind: ClipEventKind::NoteOff {
                        channel: 0,
                        note: 0,
                    },
                }; MAX_BLOCK_COMMANDS];
                self.sequencer.stop_all(&mut flush);
                for fx in self
                    .voice_fx
                    .iter_mut()
                    .chain(self.drum_fx.iter_mut())
                    .chain(self.clip_fx.iter_mut())
                {
                    fx.reset();
                }
                self.drum_group_fx.reset();
                self.bus_fx.reset();
                for rack in self.punch.iter_mut() {
                    rack.reset();
                }
            }
            Command::SetSynth { param, value } => self.set_synth(param, value),
            Command::SetDrumMacro {
                model,
                param,
                value,
            } => self.set_drum_macro(model, param, value),
            Command::SetDrumAftertouch { model, amount } => self
                .drums
                .set_aftertouch(DrumModel::from_index(model as usize), amount),
            Command::SetFx {
                target,
                param,
                value,
            } => self.set_fx(target, param, value),
            Command::SetPunchFx {
                source,
                slot,
                amount,
            } => self.punch_src(source).set_amount(slot, amount),
            Command::SetPunchLock { source, locked } => self.punch_src(source).set_locked(locked),
            Command::SetPunchGrab { source, active } => self.punch_src(source).set_grabbing(active),
            Command::SetPunchBufferPrio { mode } => {
                let mode = crate::PunchBufferPrio::from_u8(mode);
                for rack in &mut self.punch {
                    rack.set_buffer_prio(mode);
                }
            }
            Command::SetPunchHistory { enabled } => {
                for rack in &mut self.punch {
                    rack.set_history(enabled);
                }
            }
            Command::SetPunchDry { enabled } => {
                for rack in &mut self.punch {
                    rack.set_dry(enabled);
                }
            }
            Command::SetInputBypass { enabled } => {
                self.input_bypass = enabled;
            }
            Command::SetPunchRptMode { mode } => {
                let mode = crate::PunchRptMode::from_u8(mode);
                for rack in &mut self.punch {
                    rack.set_rpt_mode(mode);
                }
            }
            Command::SetPunchGrid { mode } => {
                let mode = crate::PunchGridMode::from_u8(mode);
                for rack in &mut self.punch {
                    rack.set_grid_mode(mode);
                }
            }
            Command::SetMorphPair { a, b } => {
                self.bank.set_morph_pair(a as usize, b as usize);
            }
            Command::SetTempo { bpm } => self.transport.set_bpm(bpm as f64),
            Command::SetBeatsPerBar { beats } => {
                self.transport.set_beats_per_bar(beats as u32);
            }
            Command::LaunchClip { slot, quantize } => {
                self.sequencer
                    .launch(slot as usize, absolute_frame, quantize, &self.transport);
            }
            Command::StopClip { slot, quantize } => {
                self.sequencer
                    .stop(slot as usize, absolute_frame, quantize, &self.transport);
            }
            Command::StopAllClips => {
                let mut flush = [SeqEvent {
                    frame: 0,
                    slot: 0,
                    kind: ClipEventKind::NoteOff {
                        channel: 0,
                        note: 0,
                    },
                }; MAX_BLOCK_COMMANDS];
                let n = self.sequencer.stop_all(&mut flush);
                self.apply_released(&flush[..n]);
            }
            Command::SetClipMode { slot, mode } => {
                if let Some(s) = self.sequencer.slot_mut(slot as usize) {
                    s.set_mode(mode);
                }
            }
            Command::SetClipGain { slot, value } => {
                let i = (slot as usize).min(MAX_CLIPS - 1);
                self.clip_gain[i] = value.clamp(0.0, 2.0);
            }
            Command::SetSeqCueBeep { enabled } => self.seq_cue_beep = enabled,
            Command::StartRepeat {
                owner,
                channel,
                note,
                velocity,
                division,
            } => {
                // Grid-locked repeat: the first hit waits for the next division
                // line unless the press is already (just after) on it.
                let fire_now = !REPEAT_QUANTIZE_START
                    || self.repeats.start_quantized(
                        owner,
                        channel,
                        note,
                        velocity,
                        division,
                        absolute_frame,
                        &self.transport,
                    );
                if fire_now {
                    if channel == DRUM_CHANNEL {
                        self.drums.trigger(drum_model_for_note(note), velocity);
                    } else {
                        let group = self.bank.nearer_index();
                        self.voices.note_on(channel, note, velocity, group);
                        self.voices.note_off_latched(channel, note, self.bend_semis);
                    }
                }
                if !REPEAT_QUANTIZE_START {
                    self.repeats.start(
                        owner,
                        channel,
                        note,
                        velocity,
                        division,
                        absolute_frame,
                        &self.transport,
                    );
                }
            }
            Command::StopRepeat { owner } => {
                self.repeats.stop(owner);
                if let Some(note) = note_from_hw_repeat_owner(owner) {
                    self.drums.set_aftertouch(drum_model_for_note(note), 0.0);
                }
            }
            Command::StopAllRepeats => self.repeats.stop_all(),
            Command::RepeatHit {
                owner,
                channel,
                note,
                velocity,
            } => {
                if !self.repeats.contains(owner) {
                    return;
                }
                if channel == DRUM_CHANNEL {
                    self.drums.trigger(drum_model_for_note(note), velocity);
                } else {
                    let group = self.bank.nearer_index();
                    self.voices.note_on(channel, note, velocity, group);
                    self.voices.note_off_latched(channel, note, self.bend_semis);
                }
            }
            Command::TouchDown {
                owner,
                x,
                y,
                channel,
                velocity,
            } => {
                let (xf, yf) = unpack_xy(x, y);
                // Tone / morph / vib are owned by the UI (Kaoss program Y). Do not
                // force Y→tone here — that made VIB/MORPH scrub brightness too.
                match self.kaoss.down(owner, xf, yf, channel, velocity) {
                    TouchDelta::Start {
                        channel,
                        note,
                        velocity,
                    } => self.start_touch_note(channel, note, velocity),
                    other => self.apply_touch_delta(other),
                }
            }
            Command::TouchUp { owner } => {
                let delta = self.kaoss.up(owner);
                self.apply_touch_delta(delta);
            }
            Command::TouchCancel { owner } => {
                let delta = self.kaoss.up(owner);
                self.apply_touch_delta(delta);
            }
            Command::SetKaossScale {
                scale_index,
                key,
                root_midi,
                octaves,
            } => {
                self.kaoss.configure(scale_index, key, root_midi, octaves);
                self.kaoss_seq
                    .configure(scale_index, key, root_midi, octaves);
            }
            Command::ClipTouchDown {
                owner,
                x,
                y,
                slot,
                mode,
            } => self.clip_touch_down(owner, x, y, slot, mode),
            Command::ClipTouchMove { owner, x, y, slot } => self.clip_touch_move(owner, x, y, slot),
            Command::ClipTouchUp { owner, slot } => self.clip_touch_up(owner, slot),
            Command::SetEmitMode { target, mode } => {
                let mode = EmitMode::from_u8(mode);
                match target {
                    1 => self.kaoss_emit = mode,
                    2 => self.arp_emit = mode,
                    _ => self.clip_emit = mode,
                }
            }
            Command::SetArp {
                enabled,
                latch,
                order,
                division,
                octaves,
                gate,
                capture,
            } => {
                self.arp.set_order(ArpOrder::from_u8(order));
                self.arp.set_division(ArpDivision::from_u8(division));
                self.arp.set_octaves(octaves);
                self.arp.set_gate(gate);
                self.arp.set_capture(capture);
                if let Some((ch, n)) = self.arp.set_latch(latch) {
                    self.apply_arp_voice(ch, n, 0, false, relative_frame, midi_out);
                }
                if let Some((ch, n)) = self.arp.set_enabled(enabled) {
                    self.apply_arp_voice(ch, n, 0, false, relative_frame, midi_out);
                }
            }
            Command::SetArpStep { index, interval } => self.arp.set_step(index, interval),
            Command::SetArpLen { len } => self.arp.set_len(len),
            Command::ArpVoice {
                channel,
                note,
                velocity,
                on,
            } => self.apply_arp_voice(channel, note, velocity, on, relative_frame, midi_out),
            Command::MidiEmit { status, d1, d2 } => {
                if let Some(ev) = MidiEvent::parse(&[status, d1, d2]) {
                    midi_out.push(relative_frame, ev);
                }
            }
        }
    }

    fn apply_arp_voice(
        &mut self,
        channel: u8,
        note: u8,
        velocity: u8,
        on: bool,
        relative_frame: u32,
        midi_out: &mut MidiOutSink,
    ) {
        if on {
            if let Some((ch, n)) = self.arp_live.take() {
                self.release_arp_pitch(ch, n, relative_frame, midi_out);
            }
            self.arp_live = Some((channel, note));
            if self.arp_emit.includes_local() {
                self.sound_on(channel, note, velocity, MixSource::Live);
            }
            if self.arp_emit.includes_usb() {
                midi_out.push(
                    relative_frame,
                    MidiEvent::NoteOn {
                        channel,
                        note,
                        velocity,
                    },
                );
            }
        } else {
            if self.arp_live == Some((channel, note)) {
                self.arp_live = None;
            }
            self.release_arp_pitch(channel, note, relative_frame, midi_out);
        }
    }

    fn release_arp_pitch(
        &mut self,
        channel: u8,
        note: u8,
        relative_frame: u32,
        midi_out: &mut MidiOutSink,
    ) {
        if self.arp_emit.includes_local() && channel != DRUM_CHANNEL {
            self.release_keyed_note(channel, note);
        }
        if self.arp_emit.includes_usb() {
            midi_out.push(
                relative_frame,
                MidiEvent::NoteOff {
                    channel,
                    note,
                    velocity: 0,
                },
            );
        }
    }

    /// Note-off for a live key or Kaoss voice. The current wheel is copied onto
    /// the voice so a following pitch-bend reset does not yank the decay home.
    fn release_keyed_note(&mut self, channel: u8, note: u8) {
        let bend = self.bend_semis;
        self.voices.note_off_latched(channel, note, bend);
        self.fm.note_off_latched(channel, note, bend);
        self.br.note_off_latched(channel, note, bend);
        self.clipper.note_off_latched(channel, note, bend);
    }

    fn apply_keys_backend(&mut self, backend: KeysBackend) {
        if self.keys_host.backend() == backend {
            return;
        }
        self.voices.all_notes_off_live();
        self.fm.all_notes_off();
        self.br.all_notes_off();
        self.clipper.all_notes_off_live();
        self.fm_enabled = false;
        self.br_enabled = false;
        self.clipper_enabled = false;
        self.space_enabled = false;
        self.space.set_enabled(false);
        match backend {
            KeysBackend::Wavetable => {}
            KeysBackend::Fm => {
                self.fm_enabled = true;
            }
            KeysBackend::Br => {
                self.br_enabled = true;
            }
            KeysBackend::Space => {
                self.space_enabled = true;
                self.space.set_enabled(true);
            }
            KeysBackend::Clipper => {
                self.clipper_enabled = true;
            }
        }
        self.keys_host.set_backend(backend);
    }

    fn sound_on(&mut self, channel: u8, note: u8, velocity: u8, mix: MixSource) {
        if velocity == 0 {
            self.release_keyed_note(channel, note);
            return;
        }
        if channel == DRUM_CHANNEL {
            self.drums
                .trigger_mix(drum_model_for_note(note), velocity, mix);
        } else if self.br_enabled {
            self.br.note_on(channel, note, velocity);
        } else if self.fm_enabled {
            self.fm.note_on(channel, note, velocity);
        } else if self.clipper_enabled {
            self.clipper.note_on(channel, note, velocity);
        } else {
            let group = self.bank.nearer_index();
            self.voices.note_on_mix(channel, note, velocity, group, mix);
        }
        if channel != DRUM_CHANNEL && mix == MixSource::Live {
            self.lfo.retrigger_keys();
        }
    }

    fn start_touch_note(&mut self, channel: u8, note: u8, velocity: u8) {
        self.sound_on(channel, note, velocity, MixSource::Live);
    }

    fn apply_touch_delta(&mut self, delta: TouchDelta) {
        self.apply_touch_delta_mix(delta, MixSource::Live, false, false);
    }

    fn apply_touch_delta_mix(
        &mut self,
        delta: TouchDelta,
        mix: MixSource,
        recorded: bool,
        from_seq: bool,
    ) {
        match delta {
            TouchDelta::Idle => {}
            TouchDelta::Start {
                channel,
                note,
                velocity,
            } => self.sound_on(channel, note, velocity, mix),
            TouchDelta::Retune {
                channel,
                old_note,
                new_note,
                velocity,
            } => {
                let held = if from_seq {
                    self.kaoss_seq.note_is_held(channel, old_note)
                } else {
                    self.kaoss.note_is_held(channel, old_note)
                };
                if channel != DRUM_CHANNEL && !held {
                    if !self.voices.retune(channel, old_note, new_note, recorded) {
                        if recorded {
                            self.voices.note_off_recorded(channel, old_note);
                        } else {
                            self.release_keyed_note(channel, old_note);
                        }
                        self.sound_on(channel, new_note, velocity, mix);
                    }
                } else {
                    self.sound_on(channel, new_note, velocity, mix);
                }
            }
            TouchDelta::Stop { channel, note } => {
                let held = if from_seq {
                    self.kaoss_seq.note_is_held(channel, note)
                } else {
                    self.kaoss.note_is_held(channel, note)
                };
                if channel != DRUM_CHANNEL && !held {
                    if recorded {
                        self.voices.note_off_recorded(channel, note);
                    } else {
                        self.release_keyed_note(channel, note);
                    }
                }
            }
        }
    }

    fn clip_touch_down(&mut self, owner: u32, x: u16, y: u16, slot: u8, mode: u8) {
        let (xf, yf) = unpack_xy(x, y);
        let mix = MixSource::seq_kaoss(slot as usize);
        let vel = crate::kaoss::velocity_at_y(yf);
        let idx = (owner as usize) % crate::kaoss::MAX_TOUCH_VOICES;
        self.kaoss_seq_mode[idx] = mode;
        let delta = self.kaoss_seq.down(owner, xf, yf, 0, vel);
        self.apply_touch_delta_mix(delta, mix, true, true);
        self.apply_clip_touch_y(owner, yf);
    }

    fn clip_touch_move(&mut self, owner: u32, x: u16, y: u16, slot: u8) {
        let (xf, yf) = unpack_xy(x, y);
        let mix = MixSource::seq_kaoss(slot as usize);
        let vel = crate::kaoss::velocity_at_y(yf);
        let idx = (owner as usize) % crate::kaoss::MAX_TOUCH_VOICES;
        let delta = if self.kaoss_seq_mode[idx] == 1 {
            self.kaoss_seq.follow_sticky(owner, xf, yf, vel)
        } else {
            self.kaoss_seq.follow(owner, xf, yf, vel)
        };
        self.apply_touch_delta_mix(delta, mix, true, true);
        self.apply_clip_touch_y(owner, yf);
    }

    fn clip_touch_up(&mut self, owner: u32, _slot: u8) {
        let delta = self.kaoss_seq.up(owner);
        self.apply_touch_delta_mix(
            delta,
            MixSource::seq_kaoss(SEQ_KAOSS_MIX_SLOT as usize),
            true,
            true,
        );
    }

    fn apply_clip_touch_y(&mut self, owner: u32, y: f32) {
        let Some((channel, note)) = self.kaoss_seq.note_for_owner(owner) else {
            return;
        };
        let idx = (owner as usize) % crate::kaoss::MAX_TOUCH_VOICES;
        if self.kaoss_seq_mode[idx] == 1 {
            self.voices
                .set_voice_bend(channel, note, true, KaossMapper::y_to_bend_semis(y));
        } else {
            self.voices.set_voice_tone(channel, note, true, y);
        }
    }

    fn release_kaoss(&mut self) {
        for delta in self.kaoss.stop_all() {
            self.apply_touch_delta(delta);
        }
        let deltas = self.kaoss_seq.stop_all();
        for delta in deltas {
            self.apply_touch_delta_mix(
                delta,
                MixSource::seq_kaoss(SEQ_KAOSS_MIX_SLOT as usize),
                true,
                true,
            );
        }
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

    /// Apply control commands without rendering a block. The dry-input path
    /// uses this so bypass can be turned off without waiting for a render.
    pub fn apply_scheduled(&mut self, commands: &[ScheduledCommand], midi_out: &mut MidiOutSink) {
        let absolute = self.transport.position();
        for cmd in commands.iter().take(MAX_BLOCK_COMMANDS) {
            self.apply(cmd.command, absolute, cmd.frame, midi_out);
        }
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

    fn lfo_seed_bases_from_engine(&mut self) {
        let (_, _, morph) = self.bank.morph_pair();
        let b = &mut self.lfo.bases;
        b.tone = self.tone;
        b.morph = morph;
        b.level = self.level;
        b.sweep = self.sweep;
        b.width = self.stereo_width;
        b.drum_tone = self.drums.macros_for(DrumModel::from_index(0)).tone;
        b.drum_group_fx = self.drum_group_fx.params();
        let vi = self.bank.nearer_index();
        if let Some(fx) = self.voice_fx.get(vi) {
            b.voice_fx = fx.params();
        }
        for i in 0..8 {
            b.clipper_k[i] = self.clipper.params()[i] as f32 / 127.0;
        }
    }

    fn push_lfo_effective(&mut self) {
        use crate::lfo::ModDest;
        let lfo = &self.lfo;
        self.tone = lfo.effective(ModDest::Tone);
        self.bank.set_morph(lfo.effective(ModDest::Morph));
        self.level = lfo.effective(ModDest::Level);
        self.sweep = lfo.effective(ModDest::Sweep);
        self.stereo_width = lfo.effective(ModDest::Width);
        let drum_tone = lfo.effective(ModDest::DrumTone);
        self.drums.map_macros_all(|m| m.tone = drum_tone);
        let mut dg = self.drum_group_fx.params();
        dg.drive = lfo.effective(ModDest::DrumGroupDrive);
        dg.delay_mix = lfo.effective(ModDest::DrumGroupDelayMix);
        dg.delay_time = lfo.effective(ModDest::DrumGroupDelayTime);
        dg.delay_fb = lfo.effective(ModDest::DrumGroupDelayFb);
        dg.reverb_mix = lfo.effective(ModDest::DrumGroupReverbMix);
        dg.reverb_size = lfo.effective(ModDest::DrumGroupReverbSize);
        dg.flanger_mix = lfo.effective(ModDest::DrumGroupFlangerMix);
        dg.flanger_rate = lfo.effective(ModDest::DrumGroupFlangerRate);
        self.drum_group_fx.set_params(dg);
        let vi = self.bank.nearer_index();
        if let Some(fx) = self.voice_fx.get_mut(vi) {
            let mut p = fx.params();
            p.drive = lfo.effective(ModDest::VoiceDrive);
            p.delay_mix = lfo.effective(ModDest::VoiceDelayMix);
            p.delay_time = lfo.effective(ModDest::VoiceDelayTime);
            p.delay_fb = lfo.effective(ModDest::VoiceDelayFb);
            p.reverb_mix = lfo.effective(ModDest::VoiceReverbMix);
            p.reverb_size = lfo.effective(ModDest::VoiceReverbSize);
            p.flanger_mix = lfo.effective(ModDest::VoiceFlangerMix);
            p.flanger_rate = lfo.effective(ModDest::VoiceFlangerRate);
            fx.set_params(p);
        }
        let clipper_dests = [
            ModDest::ClipperK1,
            ModDest::ClipperK2,
            ModDest::ClipperK3,
            ModDest::ClipperK4,
            ModDest::ClipperK5,
            ModDest::ClipperK6,
            ModDest::ClipperK7,
            ModDest::ClipperK8,
        ];
        for (i, dest) in clipper_dests.iter().enumerate() {
            self.clipper.set_param(i, lfo.effective(*dest));
        }
    }

    fn clipper_dest(index: usize) -> Option<crate::lfo::ModDest> {
        use crate::lfo::ModDest;
        match index {
            0 => Some(ModDest::ClipperK1),
            1 => Some(ModDest::ClipperK2),
            2 => Some(ModDest::ClipperK3),
            3 => Some(ModDest::ClipperK4),
            4 => Some(ModDest::ClipperK5),
            5 => Some(ModDest::ClipperK6),
            6 => Some(ModDest::ClipperK7),
            7 => Some(ModDest::ClipperK8),
            _ => None,
        }
    }

    pub fn lfo_session(&self) -> crate::lfo::LfoSession {
        self.lfo.session()
    }

    pub fn lfo_bank(&self) -> &crate::lfo::LfoBank {
        &self.lfo
    }

    fn set_synth(&mut self, param: SynthParam, value: f32) {
        let unit = value.clamp(0.0, 1.0);
        match param {
            SynthParam::Morph => self.lfo.bases.morph = unit,
            SynthParam::Tone => self.lfo.bases.tone = unit,
            SynthParam::Level => self.lfo.bases.level = unit,
            SynthParam::Attack => {
                self.attack_sec = map_exp_time(unit, ATTACK_SEC_MIN, ATTACK_SEC_MAX)
            }
            SynthParam::Decay => self.decay_sec = map_exp_time(unit, DECAY_SEC_MIN, DECAY_SEC_MAX),
            SynthParam::SustainLevel => self.sustain_level = unit,
            SynthParam::Release => {
                self.release_sec = map_exp_time(unit, RELEASE_SEC_MIN, RELEASE_SEC_MAX)
            }
            SynthParam::ReleaseDrift => {
                self.release_drift_semis = crate::voice::release_drift_semis(unit);
            }
            SynthParam::VibratoDepth => self.vib_depth_semis = unit * 2.0,
            SynthParam::VibratoRate => self.vib_rate_hz = 1.0 + unit * 8.0,
            SynthParam::VibratoMod => self.vib_mod = unit,
            SynthParam::VibratoAlways => self.vib_always = unit,
            SynthParam::ToneLfoRate => self.tone_lfo_rate_hz = tone_lfo_hz_from_unit(unit),
            SynthParam::ToneLfoAmount => self.tone_lfo_amount = unit,
            SynthParam::PitchBend => {
                let value = value.clamp(-24.0, 24.0);
                self.bend_target_semis = value;
                if value.abs() < 0.01 || self.bend_semis.abs() < 0.01 {
                    self.bend_semis = value;
                }
            }
            // Kit-wide knob / ALL DRUMS: rewrite only the touched field on each
            // voice. Copying model 0's whole struct used to wipe snare LEVEL
            // when a kick-side pitch/tone CC arrived.
            SynthParam::DrumPitch => self.drums.map_macros_all(|m| m.pitch = unit),
            SynthParam::DrumDecay => self.drums.map_macros_all(|m| m.decay = unit),
            SynthParam::DrumNoise => self.drums.map_macros_all(|m| m.noise = unit),
            SynthParam::DrumTone => self.lfo.bases.drum_tone = unit,
            SynthParam::DrumAmp => self.drums.map_macros_all(|m| m.level = unit),
            SynthParam::DrumLevel => self.drum_level = unit,
            SynthParam::InputLevel => self.input_level = unit,
            SynthParam::Sweep => self.lfo.bases.sweep = unit,
            SynthParam::Width => self.lfo.bases.width = unit,
            SynthParam::Sustain => {
                let on = unit >= 0.5;
                self.voices.set_sustain(on);
                self.fm.set_sustain(on);
                self.br.set_sustain(on);
                self.clipper.set_sustain(on);
            }
            SynthParam::FmEnable => {
                let enable = value > 0.5;
                if enable != self.fm_enabled {
                    if enable {
                        self.voices.all_notes_off_live();
                        self.br.all_notes_off();
                        self.clipper.all_notes_off_live();
                        self.br_enabled = false;
                        self.clipper_enabled = false;
                        self.space_enabled = false;
                        self.space.set_enabled(false);
                    } else {
                        self.fm.all_notes_off();
                    }
                    self.fm_enabled = enable;
                    if enable {
                        self.keys_host.set_backend(KeysBackend::Fm);
                    }
                }
            }
            SynthParam::BrEnable => {
                let enable = value > 0.5;
                if enable != self.br_enabled {
                    if enable {
                        self.voices.all_notes_off_live();
                        self.fm.all_notes_off();
                        self.clipper.all_notes_off_live();
                        self.fm_enabled = false;
                        self.clipper_enabled = false;
                        self.space_enabled = false;
                        self.space.set_enabled(false);
                    } else {
                        self.br.all_notes_off();
                    }
                    self.br_enabled = enable;
                    if enable {
                        self.keys_host.set_backend(KeysBackend::Br);
                    }
                }
            }
            SynthParam::ClipperEnable => {
                let enable = value > 0.5;
                if enable != self.clipper_enabled {
                    if enable {
                        self.voices.all_notes_off_live();
                        self.fm.all_notes_off();
                        self.br.all_notes_off();
                        self.fm_enabled = false;
                        self.br_enabled = false;
                        self.space_enabled = false;
                        self.space.set_enabled(false);
                    } else {
                        self.clipper.all_notes_off();
                    }
                    self.clipper_enabled = enable;
                    if enable {
                        self.keys_host.set_backend(KeysBackend::Clipper);
                    }
                }
            }
            SynthParam::ClipperEngine => {
                let id = ClipperEngineId::from_index(value.round().max(0.0) as usize);
                self.keys_host.set_clipper_engine(id, &mut self.clipper);
            }
            SynthParam::ClipperParam => {
                let (index, unit) = crate::engines::unpack_clipper_param(value);
                if let Some(slot) = self.lfo.bases.clipper_k.get_mut(index) {
                    *slot = unit;
                }
            }
            SynthParam::KeysBackend => {
                self.apply_keys_backend(KeysBackend::from_discriminant(value.round() as u8));
            }
            SynthParam::SpaceEnable => {
                let enable = value > 0.5;
                if enable != self.space_enabled {
                    if enable {
                        self.voices.all_notes_off_live();
                        self.fm.all_notes_off();
                        self.br.all_notes_off();
                        self.clipper.all_notes_off_live();
                        self.fm_enabled = false;
                        self.br_enabled = false;
                        self.clipper_enabled = false;
                    }
                    self.space_enabled = enable;
                    self.space.set_enabled(enable);
                    if enable {
                        self.keys_host.set_backend(KeysBackend::Space);
                    }
                }
            }
            SynthParam::SpaceParam => {
                let (index, unit) = crate::space::unpack_space_param(value);
                self.space.set_param(index, unit);
            }
            SynthParam::BrPreset => {
                self.br.set_preset(
                    value
                        .round()
                        .clamp(0.0, (crate::br::BR_PRESET_COUNT - 1) as f32)
                        as usize,
                );
            }
            SynthParam::BrParam => {
                let (index, unit) = crate::br::unpack_br_param(value);
                self.br.set_param(index, unit);
            }
            SynthParam::FmRecipe => {
                self.fm.set_recipe(
                    value
                        .round()
                        .clamp(0.0, (crate::fm::FM_RECIPE_COUNT - 1) as f32)
                        as usize,
                );
            }
            SynthParam::FmOp => {
                self.fm.set_selected(value.round() as usize);
            }
            SynthParam::FmConnect => {
                let (from, to, amount) = crate::fm::unpack_fm_link(value);
                self.fm.set_link(from, to, amount);
            }
            SynthParam::FmClear => {
                self.fm.clear_links();
            }
            SynthParam::FmBright => self.fm.set_bright(unit),
            SynthParam::FmClang => self.fm.set_clang(unit),
            SynthParam::FmHit => self.fm.set_hit(unit),
            SynthParam::FmTail => self.fm.set_tail(unit),
            SynthParam::FmSustain => self.fm.set_op_sustain(unit),
            SynthParam::FmWidth => self.fm.set_width(unit),
            SynthParam::FmMono => self.fm.set_mono(unit >= 0.5),
            SynthParam::FmGlide => self.fm.set_glide(unit),
            SynthParam::AcidMono => self.clipper.set_acid_mono(unit >= 0.5),
        }
        if matches!(
            param,
            SynthParam::Morph
                | SynthParam::Tone
                | SynthParam::Level
                | SynthParam::Sweep
                | SynthParam::Width
                | SynthParam::DrumTone
                | SynthParam::ClipperParam
        ) {
            self.push_lfo_effective();
        }
    }

    fn set_drum_macro(&mut self, model: u8, param: SynthParam, value: f32) {
        let unit = value.clamp(0.0, 1.0);
        let model = DrumModel::from_index(model as usize);
        let mut macros = self.drums.macros_for(model);
        match param {
            SynthParam::DrumPitch => macros.pitch = unit,
            SynthParam::DrumDecay => macros.decay = unit,
            SynthParam::DrumNoise => macros.noise = unit,
            SynthParam::DrumTone => macros.tone = unit,
            SynthParam::DrumAmp => macros.level = unit,
            _ => return,
        }
        self.drums.set_model_macros(model, macros);
    }

    fn set_fx(&mut self, target: FxTarget, param: FxParam, value: f32) {
        let unit = value.clamp(0.0, 1.0);
        let morph_voice = self.bank.nearer_index();
        match target {
            FxTarget::DrumGroup => {
                let mut p = self.lfo.bases.drum_group_fx;
                Self::write_fx_param(&mut p, param, unit);
                self.lfo.bases.drum_group_fx = p;
            }
            FxTarget::Voice(i) if i as usize == morph_voice => {
                let mut p = self.lfo.bases.voice_fx;
                Self::write_fx_param(&mut p, param, unit);
                self.lfo.bases.voice_fx = p;
            }
            _ => {
                let slot = match target {
                    FxTarget::Voice(i) => self.voice_fx.get_mut(i as usize),
                    FxTarget::Drum(i) => self.drum_fx.get_mut(i as usize),
                    FxTarget::DrumGroup => Some(&mut self.drum_group_fx),
                    FxTarget::Bus => Some(&mut self.bus_fx),
                    FxTarget::Clip(i) => self.clip_fx.get_mut(i as usize),
                };
                let Some(slot) = slot else {
                    return;
                };
                let mut params = slot.params();
                Self::write_fx_param(&mut params, param, unit);
                slot.set_params(params);
                return;
            }
        }
        self.push_lfo_effective();
    }

    fn write_fx_param(params: &mut FxParams, param: FxParam, unit: f32) {
        match param {
            FxParam::Drive => params.drive = unit,
            FxParam::DelayTime => params.delay_time = unit,
            FxParam::DelayFb => params.delay_fb = unit,
            FxParam::DelayMix => params.delay_mix = unit,
            FxParam::ReverbSize => params.reverb_size = unit,
            FxParam::ReverbMix => params.reverb_mix = unit,
            FxParam::FlangerMix => params.flanger_mix = unit,
            FxParam::FlangerRate => params.flanger_rate = unit,
            FxParam::FlangerDepth => params.flanger_depth = unit,
            FxParam::FlangerFb => params.flanger_fb = unit,
            FxParam::ChorusMix => params.chorus_mix = unit,
            FxParam::ChorusRate => params.chorus_rate = unit,
            FxParam::ChorusDepth => params.chorus_depth = unit,
            FxParam::PhaserMix => params.phaser_mix = unit,
            FxParam::PhaserRate => params.phaser_rate = unit,
            FxParam::PhaserDepth => params.phaser_depth = unit,
            FxParam::PhaserFb => params.phaser_fb = unit,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{Clip, ClipEvent, ClipVoice, LaunchMode, SEQ_CLIP_SLOT};
    use crate::kaoss::LatestTouch;
    use crate::transport::{Quantize, PPQ};

    fn engine() -> JamboxEngine {
        let mut e = JamboxEngine::new(48_000.0);
        apply_now(&mut e, Command::SetTempo { bpm: 120.0 });
        e
    }

    fn apply_now(e: &mut JamboxEngine, command: Command) {
        let mut midi = MidiOutSink::new();
        e.apply(command, 0, 0, &mut midi);
    }

    fn peak(buf: &[f32]) -> f32 {
        buf.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn silence_in_silence_out() {
        let mut e = engine();
        let mut out = vec![0.0f32; 256];
        let mut midi = MidiOutSink::new();
        e.render(&mut out, &[], &mut midi);
        assert_eq!(peak(&out), 0.0);
        assert!(midi.is_empty());
    }

    fn rising_crossings(buf: &[f32]) -> usize {
        buf.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    }

    #[test]
    fn bend_stays_on_the_note_after_the_wheel_returns() {
        let mut held = engine();
        let mut midi = MidiOutSink::new();
        apply_now(
            &mut held,
            Command::SetSynth {
                param: SynthParam::Release,
                value: 1.0,
            },
        );
        apply_now(
            &mut held,
            Command::SetSynth {
                param: SynthParam::PitchBend,
                value: 12.0,
            },
        );
        let mut out = vec![0.0f32; 2048];
        held.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 69,
                velocity: 120,
            })],
            &mut midi,
        );
        let bent = {
            let mut tail = vec![0.0f32; 2048];
            held.render(
                &mut tail,
                &[
                    ScheduledCommand::now(Command::NoteOff {
                        channel: 0,
                        note: 69,
                    }),
                    ScheduledCommand::now(Command::SetSynth {
                        param: SynthParam::PitchBend,
                        value: 0.0,
                    }),
                ],
                &mut midi,
            );
            rising_crossings(&tail)
        };

        let mut plain = engine();
        apply_now(
            &mut plain,
            Command::SetSynth {
                param: SynthParam::Release,
                value: 1.0,
            },
        );
        let mut out = vec![0.0f32; 2048];
        plain.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 69,
                velocity: 120,
            })],
            &mut midi,
        );
        let mut tail = vec![0.0f32; 2048];
        plain.render(
            &mut tail,
            &[ScheduledCommand::now(Command::NoteOff {
                channel: 0,
                note: 69,
            })],
            &mut midi,
        );
        let open = rising_crossings(&tail).max(1);
        let ratio = bent as f32 / open as f32;
        assert!(
            (ratio - 2.0).abs() < 0.35,
            "release should keep the +12 bend after the wheel centers, ratio {ratio} ({open} vs {bent})"
        );
    }

    #[test]
    fn sustain_holds_a_live_note_until_the_pedal_lifts() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::NoteOn {
                channel: 0,
                note: 60,
                velocity: 120,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Sustain,
                value: 1.0,
            },
        );
        apply_now(
            &mut e,
            Command::NoteOff {
                channel: 0,
                note: 60,
            },
        );
        assert_eq!(e.voices.held_count(), 1, "pedal must keep the key gated");
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Sustain,
                value: 0.0,
            },
        );
        assert_eq!(e.voices.held_count(), 0, "lifting CC64 must start release");
    }

    #[test]
    fn a_note_makes_sound() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        let cmds = [ScheduledCommand::now(Command::NoteOn {
            channel: 0,
            note: 69,
            velocity: 120,
        })];
        e.render(&mut out, &cmds, &mut midi);
        assert!(peak(&out) > 0.01);
        assert_eq!(e.status().active_voices, 1);
    }

    #[test]
    fn fm_enable_routes_keys_to_the_fm_playground() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmEnable,
                value: 1.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmRecipe,
                value: 0.0,
            },
        );
        let mut out = vec![0.0f32; 1024];
        let mut midi = MidiOutSink::new();
        let cmds = [ScheduledCommand::now(Command::NoteOn {
            channel: 0,
            note: 72,
            velocity: 120,
        })];
        e.render(&mut out, &cmds, &mut midi);
        assert!(
            peak(&out) > 0.01,
            "FM playground should be audible, peak={}",
            peak(&out)
        );
        assert_eq!(e.voices.active_count(), 0, "wavetable should stay quiet");
        assert_eq!(e.fm.active_count(), 1);
        assert_eq!(e.status().active_voices, 1);
    }

    #[test]
    fn fm_connect_keeps_the_packed_draw_value() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmEnable,
                value: 1.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmClear,
                value: 1.0,
            },
        );
        let packed = crate::fm::pack_fm_link(0, 3, 0.8);
        assert!(
            packed > 1.0,
            "packed draw must survive the 0..1 unit clamp, got {packed}"
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmConnect,
                value: packed,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmOp,
                value: 1.0,
            },
        );
        assert!((e.fm.patch().matrix[0][3] - 0.8).abs() < 0.02);
        assert_eq!(e.fm.selected(), 1);
    }

    #[test]
    fn fm_op_4_and_5_select_e_and_f_not_clamped_to_unit() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmRecipe,
                value: 0.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmOp,
                value: 4.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmClang,
                value: 0.91,
            },
        );
        assert_eq!(e.fm.selected(), 4);
        assert!((e.fm.patch().ops[4].ratio - 0.91).abs() < 0.01);
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmOp,
                value: 5.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmClang,
                value: 0.12,
            },
        );
        assert_eq!(e.fm.selected(), 5);
        assert!((e.fm.patch().ops[5].ratio - 0.12).abs() < 0.01);
        assert!((e.fm.patch().ops[4].ratio - 0.91).abs() < 0.01);
    }

    #[test]
    fn fm_sustain_sets_the_selected_op_held_level() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmRecipe,
                value: 0.0,
            },
        );
        let bell_sus = e.fm.patch().ops[3].sustain;
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmOp,
                value: 3.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmSustain,
                value: 0.91,
            },
        );
        assert!(
            (e.fm.patch().ops[3].sustain - 0.91).abs() < 0.01,
            "fm_sustain must override recipe sustain ({bell_sus})"
        );
    }

    #[test]
    fn a_mid_block_note_stays_silent_until_its_frame() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        let cmds = [ScheduledCommand {
            frame: 256,
            command: Command::NoteOn {
                channel: 0,
                note: 69,
                velocity: 127,
            },
        }];
        e.render(&mut out, &cmds, &mut midi);
        assert_eq!(peak(&out[..256]), 0.0, "sound before its frame");
        assert!(peak(&out[256..]) > 0.0, "no sound after its frame");
    }

    #[test]
    fn drum_channel_hits_the_kit_not_the_keys() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        let cmds = [ScheduledCommand::now(Command::NoteOn {
            channel: DRUM_CHANNEL,
            note: 36,
            velocity: 120,
        })];
        e.render(&mut out, &cmds, &mut midi);
        assert_eq!(e.status().active_voices, 0);
        assert_eq!(e.status().active_drums, 1);
        assert!(peak(&out) > 0.0);
    }

    #[test]
    fn keys_level_does_not_duck_the_kit() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Level,
                    value: 0.0,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: DRUM_CHANNEL,
                    note: 36,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert!(
            peak(&out) > 0.05,
            "kit must still speak when melody level is zero"
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetSynth {
                param: SynthParam::DrumLevel,
                value: 0.0,
            })],
            &mut midi,
        );
        assert_eq!(peak(&out), 0.0, "drum_level 0 must silence the kit");
    }

    #[test]
    fn input_bypass_flag_follows_the_command() {
        let mut e = engine();
        let mut out = vec![0.0f32; 32];
        let mut midi = MidiOutSink::new();
        assert!(!e.input_bypass());
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetInputBypass {
                enabled: true,
            })],
            &mut midi,
        );
        assert!(e.input_bypass());
        e.apply_scheduled(
            &[ScheduledCommand::now(Command::SetInputBypass {
                enabled: false,
            })],
            &mut midi,
        );
        assert!(!e.input_bypass());
    }

    #[test]
    fn punch_dry_flag_follows_the_command() {
        let mut e = engine();
        let mut midi = MidiOutSink::new();
        assert!(!e.punch_dry());
        e.apply_scheduled(
            &[ScheduledCommand::now(Command::SetPunchDry {
                enabled: true,
            })],
            &mut midi,
        );
        assert!(e.punch_dry());
        e.apply_scheduled(
            &[ScheduledCommand::now(Command::SetPunchDry {
                enabled: false,
            })],
            &mut midi,
        );
        assert!(!e.punch_dry());
    }

    #[test]
    fn live_input_mixes_onto_master_before_punch() {
        let mut e = engine();
        let mut out = vec![0.0f32; 128];
        let mut midi = MidiOutSink::new();
        e.set_input_block(&[0.4f32; 128]);
        e.render(&mut out, &[], &mut midi);
        assert!(
            peak(&out) < 1e-4,
            "input_level defaults to 0 so a mic cannot feedback"
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetSynth {
                param: SynthParam::InputLevel,
                value: 1.0,
            })],
            &mut midi,
        );
        e.set_input_block(&[0.4f32; 128]);
        e.render(&mut out, &[], &mut midi);
        assert!(
            peak(&out) > 0.2,
            "armed input_level must put capture on the master, peak={}",
            peak(&out)
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetPunchFx {
                source: PunchSource::Mic as u8,
                slot: crate::PUNCH_CRUSH,
                amount: 1.0,
            })],
            &mut midi,
        );
        e.set_input_block(&[0.4f32; 128]);
        e.render(&mut out, &[], &mut midi);
        assert!(peak(&out) > 0.05);
    }

    #[test]
    fn stereo_input_keeps_left_and_right() {
        let mut e = engine();
        let mut out = vec![0.0f32; 64];
        let mut midi = MidiOutSink::new();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::InputLevel,
                value: 1.0,
            },
        );
        let left = [0.6f32; 64];
        let right = [0.0f32; 64];
        e.set_input_stereo(&left, &right);
        e.render(&mut out, &[], &mut midi);
        let (l, r) = e.last_stereo();
        assert!(
            l.iter().any(|s| *s > 0.2),
            "left capture must reach the left bus"
        );
        assert!(
            r.iter().all(|s| s.abs() < 0.05),
            "right must stay quiet when only left is fed, got peak {}",
            peak(r)
        );
    }

    #[test]
    fn width_zero_keeps_keys_dual_mono() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetMorphPair { a: 0, b: 2 }),
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Morph,
                    value: 0.5,
                }),
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Width,
                    value: 0.0,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        let (l, r) = e.last_stereo();
        let n = l.len().min(r.len());
        let err: f32 = (0..n).map(|i| (l[i] - r[i]).abs()).fold(0.0, f32::max);
        assert!(peak(l) > 0.01, "keys must speak");
        assert!(err < 1e-4, "width 0 must stay dual-mono, peak diff {err}");
    }

    #[test]
    fn morph_width_separates_left_and_right() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetMorphPair { a: 0, b: 2 }),
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Morph,
                    value: 0.5,
                }),
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Width,
                    value: 1.0,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        let (l, r) = e.last_stereo();
        let n = l.len().min(r.len());
        let err: f32 = (0..n).map(|i| (l[i] - r[i]).abs()).fold(0.0, f32::max);
        assert!(peak(l) > 0.01 && peak(r) > 0.01, "both sides must speak");
        assert!(err > 0.02, "A/B morph should image L vs R, peak diff {err}");
    }

    #[test]
    fn sweep_hard_left_mutes_the_right_bus() {
        let mut e = engine();
        let mut out = vec![0.0f32; 256];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Sweep,
                    value: 0.0,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 69,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        let (l, r) = e.last_stereo();
        assert!(peak(l) > 0.01, "hard left must still speak on L");
        assert!(peak(r) < 1e-4, "hard left must mute R, peak={}", peak(r));
    }

    #[test]
    fn drum_level_does_not_duck_the_keys() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::DrumLevel,
                    value: 0.0,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 69,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert!(
            peak(&out) > 0.01,
            "melody must still speak when kit level is zero"
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetSynth {
                param: SynthParam::Level,
                value: 0.0,
            })],
            &mut midi,
        );
        assert_eq!(peak(&out), 0.0, "keys level 0 must silence the melody");
    }

    #[test]
    fn live_level_does_not_duck_clip_keys() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Level,
                    value: 0.0,
                }),
                ScheduledCommand::now(Command::ClipNoteOn {
                    slot: 0,
                    channel: 0,
                    note: 69,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert!(
            peak(&out) > 0.01,
            "sequenced keys must still speak when LIVE is down"
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetClipGain {
                slot: 0,
                value: 0.0,
            })],
            &mut midi,
        );
        assert_eq!(peak(&out), 0.0, "clip gain 0 must silence that clip");
    }

    #[test]
    fn live_level_does_not_duck_fm_clip_keys() {
        let mut e = engine();
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 69,
                    velocity: 120,
                },
            }],
            PPQ * 4,
        );
        e.apply_clip_update(
            0,
            Some(Box::new(clip)),
            Some(LaunchMode::Loop),
            Some(1.0),
            Some(ClipVoice {
                fm: true,
                ..ClipVoice::default()
            }),
        );
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Level,
                    value: 0.0,
                }),
                ScheduledCommand::now(Command::ClipNoteOn {
                    slot: 0,
                    channel: 0,
                    note: 69,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert!(
            peak(&out) > 0.01,
            "sequenced FM keys must still speak when LIVE is down"
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetClipGain {
                slot: 0,
                value: 0.0,
            })],
            &mut midi,
        );
        assert_eq!(peak(&out), 0.0, "clip gain 0 must silence FM clip keys");
    }

    #[test]
    fn clip_gain_does_not_duck_live_keys() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::SetClipGain {
                    slot: 0,
                    value: 0.0,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 69,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert!(
            peak(&out) > 0.01,
            "live keys must still speak when a clip fader is down"
        );
    }

    #[test]
    fn clips_emit_midi_out_for_din() {
        let mut e = engine();
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 100,
                },
            }],
            PPQ,
        );
        e.sequencer_mut().slot_mut(0).unwrap().set_clip(Some(clip));
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );

        let mut out = vec![0.0f32; 256];
        let mut midi = MidiOutSink::new();
        e.render(&mut out, &[], &mut midi);
        assert_eq!(midi.len(), 1);
        assert!(matches!(midi.as_slice()[0].1, MidiEvent::NoteOn { .. }));
    }

    #[test]
    fn clip_local_only_plays_locally_without_midi_out() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetEmitMode {
                target: 0,
                mode: EmitMode::Local as u8,
            },
        );
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 100,
                },
            }],
            PPQ,
        );
        e.sequencer_mut().slot_mut(0).unwrap().set_clip(Some(clip));
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(&mut out, &[], &mut midi);
        assert!(midi.is_empty());
        assert!(peak(&out) > 0.01);
        assert_eq!(e.status().active_voices, 1);
    }

    #[test]
    fn clip_usb_only_emits_midi_without_local_voices() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetEmitMode {
                target: 0,
                mode: EmitMode::Usb as u8,
            },
        );
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 100,
                },
            }],
            PPQ,
        );
        e.sequencer_mut().slot_mut(0).unwrap().set_clip(Some(clip));
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(&mut out, &[], &mut midi);
        assert_eq!(midi.len(), 1);
        assert!(matches!(midi.as_slice()[0].1, MidiEvent::NoteOn { .. }));
        assert_eq!(e.status().active_voices, 0);
        assert_eq!(peak(&out), 0.0);
    }

    #[test]
    fn midi_emit_appears_in_sink() {
        let mut e = engine();
        let mut out = vec![0.0f32; 64];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::MidiEmit {
                status: 0xb0,
                d1: 12,
                d2: 64,
            })],
            &mut midi,
        );
        assert_eq!(midi.len(), 1);
        assert!(matches!(
            midi.as_slice()[0].1,
            MidiEvent::ControlChange {
                controller: 12,
                value: 64,
                ..
            }
        ));
    }

    #[test]
    fn panic_kills_voices_and_clips() {
        let mut e = engine();
        let mut out = vec![0.0f32; 256];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 60,
                velocity: 120,
            })],
            &mut midi,
        );
        assert_eq!(e.status().active_voices, 1);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::Panic)],
            &mut midi,
        );
        assert_eq!(e.status().active_voices, 0);
        assert_eq!(peak(&out), 0.0);
    }

    #[test]
    fn transport_advances_by_the_block_size() {
        let mut e = engine();
        let mut out = vec![0.0f32; 128];
        let mut midi = MidiOutSink::new();
        e.render(&mut out, &[], &mut midi);
        e.render(&mut out, &[], &mut midi);
        assert_eq!(e.transport().position(), 256);
    }

    #[test]
    fn output_never_clips_the_dac() {
        let mut e = engine();
        let mut cmds = Vec::new();
        for note in 40..56u8 {
            cmds.push(ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note,
                velocity: 127,
            }));
        }
        cmds.push(ScheduledCommand::now(Command::SetSynth {
            param: SynthParam::Level,
            value: 1.0,
        }));
        let mut out = vec![0.0f32; 1024];
        let mut midi = MidiOutSink::new();
        for _ in 0..8 {
            e.render(&mut out, &cmds, &mut midi);
            assert!(peak(&out) <= 1.0, "soft limiter must hold the rails");
        }
    }

    #[test]
    fn fx_commands_reach_the_right_insert() {
        let mut e = engine();
        let mut out = vec![0.0f32; 64];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::SetFx {
                target: FxTarget::Drum(0),
                param: FxParam::DelayMix,
                value: 0.7,
            })],
            &mut midi,
        );
        assert!((e.fx_params(FxTarget::Drum(0)).delay_mix - 0.7).abs() < 1e-6);
        assert_eq!(e.fx_params(FxTarget::Bus).delay_mix, 0.0);
        assert_eq!(e.fx_params(FxTarget::Voice(0)).delay_mix, 0.0);
    }

    #[test]
    fn punch_crush_changes_a_held_note() {
        let mut dry = engine();
        let mut wet = engine();
        apply_now(
            &mut wet,
            Command::SetPunchFx {
                source: PunchSource::Keys as u8,
                slot: crate::PUNCH_CRUSH,
                amount: 1.0,
            },
        );
        let cmds = [ScheduledCommand::now(Command::NoteOn {
            channel: 0,
            note: 69,
            velocity: 120,
        })];
        let mut dry_buf = vec![0.0f32; 1024];
        let mut wet_buf = vec![0.0f32; 1024];
        let mut midi = MidiOutSink::new();
        dry.render(&mut dry_buf, &cmds, &mut midi);
        wet.render(&mut wet_buf, &cmds, &mut midi);
        let diff: f32 = dry_buf
            .iter()
            .zip(wet_buf.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 1.0, "crush should grit the master, diff={diff}");
        assert!(peak(&wet_buf) > 0.01);
    }

    #[test]
    fn keys_punch_fx_wet_both_channels() {
        let notes = [(0u8, 57u8), (0, 64), (0, 71), (0, 76)];
        let render_stereo = |slot: Option<u8>| -> (Vec<f32>, Vec<f32>) {
            let mut e = engine();
            let mut midi = MidiOutSink::new();
            let on: Vec<ScheduledCommand> = notes
                .iter()
                .map(|(channel, note)| {
                    ScheduledCommand::now(Command::NoteOn {
                        channel: *channel,
                        note: *note,
                        velocity: 110,
                    })
                })
                .collect();
            let mut buf = vec![0.0f32; 4096];
            e.render(&mut buf, &on, &mut midi);
            if let Some(slot) = slot {
                apply_now(
                    &mut e,
                    Command::SetPunchFx {
                        source: PunchSource::Keys as u8,
                        slot,
                        amount: 0.8,
                    },
                );
            }
            let (mut l, mut r) = (Vec::new(), Vec::new());
            for _ in 0..12 {
                e.render(&mut buf, &[], &mut midi);
                let (bl, br) = e.last_stereo();
                l.extend_from_slice(bl);
                r.extend_from_slice(br);
            }
            (l, r)
        };
        let diff =
            |a: &[f32], b: &[f32]| -> f32 { a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum() };
        let (dry_l, dry_r) = render_stereo(None);
        assert!(diff(&dry_l, &dry_r) > 1.0, "test needs a stereo image");
        for (name, slot) in [
            ("RPT", crate::PUNCH_RPT),
            ("TAPE", crate::PUNCH_TAPE),
            ("LPF", crate::PUNCH_LPF),
            ("HPF", crate::PUNCH_HPF),
            ("SLICE", crate::PUNCH_SLICE),
            ("DROP", crate::PUNCH_DROP),
            ("CRUSH", crate::PUNCH_CRUSH),
        ] {
            let (l, r) = render_stereo(Some(slot));
            let dl = diff(&l, &dry_l);
            let dr = diff(&r, &dry_r);
            assert!(dl > 1.0, "{name}: left must be wet, diff={dl}");
            assert!(dr > 1.0, "{name}: right must be wet, diff={dr}");
            assert!(
                dr > 0.25 * dl,
                "{name}: right wetness must be comparable to left, L={dl} R={dr}"
            );
            assert!(diff(&l, &r) > 1.0, "{name}: stereo image must survive");
        }
    }

    #[test]
    fn drum_crush_does_not_touch_keys() {
        let mut dry = engine();
        let mut wet = engine();
        apply_now(
            &mut wet,
            Command::SetPunchFx {
                source: PunchSource::Drums as u8,
                slot: crate::PUNCH_CRUSH,
                amount: 1.0,
            },
        );
        let cmds = [ScheduledCommand::now(Command::NoteOn {
            channel: 0,
            note: 69,
            velocity: 120,
        })];
        let mut dry_buf = vec![0.0f32; 1024];
        let mut wet_buf = vec![0.0f32; 1024];
        let mut midi = MidiOutSink::new();
        dry.render(&mut dry_buf, &cmds, &mut midi);
        wet.render(&mut wet_buf, &cmds, &mut midi);
        let diff: f32 = dry_buf
            .iter()
            .zip(wet_buf.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff < 1e-3, "kit punch must leave keys alone, diff={diff}");
    }

    #[test]
    fn bus_send_and_delay_wet_a_locked_grab() {
        let mut dry = engine();
        let mut wet = engine();
        let on = [ScheduledCommand::now(Command::NoteOn {
            channel: 0,
            note: 69,
            velocity: 120,
        })];
        let mut buf = vec![0.0f32; 4096];
        let mut midi = MidiOutSink::new();
        dry.render(&mut buf, &on, &mut midi);
        wet.render(&mut buf, &on, &mut midi);
        apply_now(
            &mut dry,
            Command::SetPunchLock {
                source: 0,
                locked: true,
            },
        );
        apply_now(
            &mut wet,
            Command::SetPunchLock {
                source: 0,
                locked: true,
            },
        );
        apply_now(
            &mut dry,
            Command::NoteOff {
                channel: 0,
                note: 69,
            },
        );
        apply_now(
            &mut wet,
            Command::NoteOff {
                channel: 0,
                note: 69,
            },
        );
        apply_now(
            &mut wet,
            Command::SetFx {
                target: FxTarget::Bus,
                param: FxParam::DelayMix,
                value: 0.95,
            },
        );
        apply_now(
            &mut wet,
            Command::SetFx {
                target: FxTarget::Bus,
                param: FxParam::DelayFb,
                value: 0.7,
            },
        );
        apply_now(
            &mut wet,
            Command::SetPunchFx {
                source: 0,
                slot: crate::PUNCH_SEND,
                amount: 1.0,
            },
        );
        let mut dry_buf = vec![0.0f32; 8192];
        let mut wet_buf = vec![0.0f32; 8192];
        dry.render(&mut dry_buf, &[], &mut midi);
        wet.render(&mut wet_buf, &[], &mut midi);
        assert!(peak(&dry_buf) > 0.05, "locked freeze must keep playing");
        let diff: f32 = dry_buf
            .iter()
            .zip(wet_buf.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            diff > 5.0,
            "bus delay/SEND must wet the freeze after punch, diff={diff}"
        );
    }

    #[test]
    fn voice_delay_keeps_echoing_after_the_note_ends() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Release,
                value: 0.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetFx {
                target: FxTarget::Voice(0),
                param: FxParam::DelayTime,
                value: 0.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetFx {
                target: FxTarget::Voice(0),
                param: FxParam::DelayFb,
                value: 0.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetFx {
                target: FxTarget::Voice(0),
                param: FxParam::DelayMix,
                value: 0.7,
            },
        );

        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 69,
                velocity: 120,
            })],
            &mut midi,
        );
        assert!(peak(&out) > 0.01, "note should speak");

        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOff {
                channel: 0,
                note: 69,
            })],
            &mut midi,
        );
        for _ in 0..8 {
            if e.status().active_voices == 0 {
                break;
            }
            e.render(&mut out, &[], &mut midi);
        }
        assert_eq!(
            e.status().active_voices,
            0,
            "dry voice must be gone before we listen for the echo"
        );

        // 50 ms delay; the note lived in the first ~20 ms, so the repeat
        // lands just after the voice is reclaimed.
        let mut tail = 0.0f32;
        for _ in 0..12 {
            e.render(&mut out, &[], &mut midi);
            tail = tail.max(peak(&out));
        }
        assert!(
            tail > 0.01,
            "insert delay should keep ringing after the strum lifts, peak={tail}"
        );
    }

    #[test]
    fn tone_lowpass_mid_is_brighter_than_dark() {
        let sr = 44100.0_f32;
        let src: Vec<f32> = (0..512)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        let mut dark = src.clone();
        let mut mid = src.clone();
        let mut lp_d = 0.0_f32;
        let mut bp_d = 0.0_f32;
        let mut lp_m = 0.0_f32;
        let mut bp_m = 0.0_f32;
        apply_tone_lowpass(&mut dark, 0.0, &mut lp_d, &mut bp_d, sr);
        apply_tone_lowpass(&mut mid, 0.5, &mut lp_m, &mut bp_m, sr);
        let peak = |v: &[f32]| v.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!(peak(&mid) > peak(&dark) * 1.2);
    }

    #[test]
    fn attack_knob_uses_python_exponential_map() {
        assert!((map_exp_time(0.0, ATTACK_SEC_MIN, ATTACK_SEC_MAX) - 0.002).abs() < 1e-6);
        assert!((map_exp_time(1.0, ATTACK_SEC_MIN, ATTACK_SEC_MAX) - 0.400).abs() < 1e-6);
        let mid = map_exp_time(0.5, ATTACK_SEC_MIN, ATTACK_SEC_MAX);
        // Linear map would be ~0.201 s; Python's log curve is ~0.028 s.
        assert!(mid < 0.04 && mid > 0.02);
    }

    #[test]
    fn vibrato_stays_off_until_mod_or_always() {
        let mut dry = engine();
        let mut wet = engine();
        for e in [&mut dry, &mut wet] {
            apply_now(
                e,
                Command::SetSynth {
                    param: SynthParam::VibratoDepth,
                    value: 1.0,
                },
            );
            apply_now(
                e,
                Command::NoteOn {
                    channel: 0,
                    note: 69,
                    velocity: 127,
                },
            );
        }
        apply_now(
            &mut wet,
            Command::SetSynth {
                param: SynthParam::VibratoAlways,
                value: 1.0,
            },
        );
        let mut dry_buf = vec![0.0f32; 2048];
        let mut wet_buf = vec![0.0f32; 2048];
        let mut midi = MidiOutSink::new();
        dry.render(&mut dry_buf, &[], &mut midi);
        wet.render(&mut wet_buf, &[], &mut midi);
        let diff: f32 = dry_buf
            .iter()
            .zip(wet_buf.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            diff > 0.5,
            "always-on vibrato should detune vs gated-off, diff={diff}"
        );
    }

    #[test]
    fn mod_wheel_wobbles_wavetable_and_fm() {
        fn wobble(fm: bool) -> f32 {
            let mut dry = engine();
            let mut wet = engine();
            for e in [&mut dry, &mut wet] {
                if fm {
                    apply_now(
                        e,
                        Command::SetSynth {
                            param: SynthParam::FmEnable,
                            value: 1.0,
                        },
                    );
                }
                apply_now(
                    e,
                    Command::NoteOn {
                        channel: 0,
                        note: 69,
                        velocity: 120,
                    },
                );
            }
            apply_now(
                &mut wet,
                Command::SetSynth {
                    param: SynthParam::VibratoMod,
                    value: 1.0,
                },
            );
            let mut dry_buf = vec![0.0f32; 8192];
            let mut wet_buf = vec![0.0f32; 8192];
            let mut midi = MidiOutSink::new();
            dry.render(&mut dry_buf, &[], &mut midi);
            wet.render(&mut wet_buf, &[], &mut midi);
            dry_buf
                .iter()
                .zip(wet_buf.iter())
                .map(|(a, b)| (a - b).abs())
                .sum()
        }
        let wave = wobble(false);
        let fm = wobble(true);
        assert!(
            wave > 1.0,
            "mod wheel should wobble a wavetable note, diff={wave}"
        );
        assert!(fm > 1.0, "mod wheel should wobble an FM note, diff={fm}");
    }

    #[test]
    fn tone_lfo_hz_is_slow_at_the_bottom_and_fast_at_the_top() {
        assert!((tone_lfo_hz_from_unit(0.0) - TONE_LFO_HZ_MIN).abs() < 1e-5);
        assert!((tone_lfo_hz_from_unit(1.0) - TONE_LFO_HZ_MAX).abs() < 1e-5);
        let mid = tone_lfo_hz_from_unit(0.5);
        assert!(mid > TONE_LFO_HZ_MIN * 1.5);
        assert!(mid < (TONE_LFO_HZ_MIN + TONE_LFO_HZ_MAX) * 0.5);
    }

    #[test]
    fn tone_lfo_moves_the_filter_vs_sticky_tone() {
        let mut dry = engine();
        let mut wet = engine();
        for e in [&mut dry, &mut wet] {
            apply_now(
                e,
                Command::SetSynth {
                    param: SynthParam::Tone,
                    value: 0.5,
                },
            );
            apply_now(
                e,
                Command::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 127,
                },
            );
        }
        apply_now(
            &mut wet,
            Command::SetSynth {
                param: SynthParam::ToneLfoRate,
                value: 1.0,
            },
        );
        apply_now(
            &mut wet,
            Command::SetSynth {
                param: SynthParam::ToneLfoAmount,
                value: 1.0,
            },
        );
        let mut dry_buf = vec![0.0f32; 2048];
        let mut wet_buf = vec![0.0f32; 2048];
        let mut midi = MidiOutSink::new();
        // Let envelopes match, then compare a block where the LFO has moved.
        dry.render(&mut dry_buf, &[], &mut midi);
        wet.render(&mut wet_buf, &[], &mut midi);
        dry.render(&mut dry_buf, &[], &mut midi);
        wet.render(&mut wet_buf, &[], &mut midi);
        let diff: f32 = dry_buf
            .iter()
            .zip(wet_buf.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            diff > 0.5,
            "tone LFO should wah the filter vs sticky tone, diff={diff}"
        );
    }

    #[test]
    fn a_loop_keeps_time_while_commands_flood_in() {
        // The point of the rewrite: UI chatter must not move the beat.
        let mut e = engine();
        let clip = Clip::new(
            (0..4)
                .map(|beat| ClipEvent {
                    tick: beat * PPQ,
                    kind: ClipEventKind::NoteOn {
                        channel: DRUM_CHANNEL,
                        note: 36,
                        velocity: 110,
                    },
                })
                .collect(),
            PPQ * 4,
        );
        e.sequencer_mut().slot_mut(0).unwrap().set_clip(Some(clip));
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );

        let beat = e.transport().samples_per_beat() as u64;
        let mut out = vec![0.0f32; 128];
        let mut midi = MidiOutSink::new();
        let mut hits = Vec::new();
        let mut pos = 0u64;
        while pos < beat * 8 {
            // A knob being dragged every single block.
            let noise = [
                ScheduledCommand::now(Command::SetSynth {
                    param: SynthParam::Morph,
                    value: (pos % 100) as f32 / 100.0,
                }),
                ScheduledCommand::now(Command::SetFx {
                    target: FxTarget::Bus,
                    param: FxParam::ReverbMix,
                    value: 0.1,
                }),
            ];
            e.render(&mut out, &noise, &mut midi);
            for (frame, _) in midi.as_slice() {
                hits.push(pos + *frame as u64);
            }
            pos += 128;
        }
        let expected: Vec<u64> = (0..8).map(|i| i * beat).collect();
        assert_eq!(hits, expected);
    }

    #[test]
    fn a_kaoss_touch_starts_and_releases_a_voice() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        let (x, y) = crate::kaoss::pack_xy(0.0, 1.0);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::TouchDown {
                owner: 7,
                x,
                y,
                channel: 0,
                velocity: 120,
            })],
            &mut midi,
        );
        assert_eq!(e.status().active_voices, 1);
        assert!(peak(&out) > 0.01);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::TouchUp { owner: 7 })],
            &mut midi,
        );
        assert_eq!(e.active_touches(), 0);
    }

    #[test]
    fn clip_kaoss_touch_sounds_on_the_kaoss_mix_bus() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        let (x, y) = crate::kaoss::pack_xy(0.2, 0.8);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::ClipTouchDown {
                owner: 1,
                x,
                y,
                slot: SEQ_CLIP_SLOT,
                mode: 0,
            })],
            &mut midi,
        );
        assert!(
            peak(&out) > 0.01,
            "recorded Kaoss gesture should make sound"
        );
        apply_now(
            &mut e,
            Command::SetClipGain {
                slot: SEQ_KAOSS_MIX_SLOT,
                value: 0.0,
            },
        );
        e.render(&mut out, &[], &mut midi);
        assert!(
            peak(&out) < 0.02,
            "KSS fader at zero should mute the recorded pad"
        );
    }

    #[test]
    fn lifting_one_kaoss_finger_leaves_the_other_sounding() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        let (x_low, y) = crate::kaoss::pack_xy(0.0, 0.8);
        let (x_high, _) = crate::kaoss::pack_xy(1.0, 0.8);
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::TouchDown {
                    owner: 1,
                    x: x_low,
                    y,
                    channel: 0,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::TouchDown {
                    owner: 2,
                    x: x_high,
                    y,
                    channel: 0,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert_eq!(e.active_touches(), 2);
        assert_eq!(e.voices.held_count(), 2);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::TouchUp { owner: 1 })],
            &mut midi,
        );
        assert_eq!(e.active_touches(), 1);
        assert_eq!(e.voices.held_count(), 1);
        assert!(peak(&out) > 0.01);
    }

    #[test]
    fn smearing_one_kaoss_finger_onto_another_does_not_steal() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        let (x_low, y) = crate::kaoss::pack_xy(0.0, 0.8);
        let (x_high, _) = crate::kaoss::pack_xy(1.0, 0.8);
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::TouchDown {
                    owner: 1,
                    x: x_low,
                    y,
                    channel: 0,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::TouchDown {
                    owner: 2,
                    x: x_high,
                    y,
                    channel: 0,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        e.sync_touches(&[LatestTouch {
            owner: 1,
            x: 1.0,
            y: 0.8,
            channel: 0,
            velocity: 120,
        }]);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::TouchUp { owner: 1 })],
            &mut midi,
        );
        assert_eq!(e.active_touches(), 1);
        assert_eq!(
            e.voices.held_count(),
            1,
            "the remaining finger's note must keep sounding after a smear lift"
        );
        assert!(peak(&out) > 0.01);
    }

    #[test]
    fn coalesced_moves_cannot_keep_a_note_after_lift() {
        let mut e = engine();
        let mut out = vec![0.0f32; 256];
        let mut midi = MidiOutSink::new();
        let (x, y) = crate::kaoss::pack_xy(0.0, 0.8);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::TouchDown {
                owner: 3,
                x,
                y,
                channel: 0,
                velocity: 110,
            })],
            &mut midi,
        );
        let moves: Vec<LatestTouch> = (0..100)
            .map(|i| LatestTouch {
                owner: 3,
                x: i as f32 / 99.0,
                y: 0.8,
                channel: 0,
                velocity: 110,
            })
            .collect();
        e.sync_touches(&moves);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::TouchUp { owner: 3 })],
            &mut midi,
        );
        e.sync_touches(&moves[50..]);
        assert_eq!(e.active_touches(), 0);
    }

    #[test]
    fn a_held_repeat_keeps_time_while_other_pads_fire() {
        let mut e = engine();
        let mut out = vec![0.0f32; 128];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::StartRepeat {
                owner: 41,
                channel: DRUM_CHANNEL,
                note: 36,
                velocity: 110,
                division: crate::RepeatDivision::Quarter,
            })],
            &mut midi,
        );
        assert_eq!(e.status().active_repeats, 1);
        assert_eq!(e.status().active_drums, 1);

        let beat = e.transport().samples_per_beat() as u64;
        let mut pos = 128u64;
        let mut extra_hits = 0u32;
        while pos < beat {
            e.render(
                &mut out,
                &[ScheduledCommand::now(Command::NoteOn {
                    channel: DRUM_CHANNEL,
                    note: 38,
                    velocity: 120,
                })],
                &mut midi,
            );
            extra_hits += 1;
            pos += 128;
        }
        assert!(extra_hits > 0);
        assert_eq!(e.status().active_repeats, 1);
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::StopRepeat { owner: 41 })],
            &mut midi,
        );
        assert_eq!(e.status().active_repeats, 0);
    }

    #[test]
    fn drum_macro_command_is_per_model() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetDrumMacro {
                model: DrumModel::Kick.index() as u8,
                param: SynthParam::DrumPitch,
                value: 1.0,
            },
        );
        assert!((e.drum_macros_for(DrumModel::Kick).pitch - 1.0).abs() < 1e-6);
        assert!(
            (e.drum_macros_for(DrumModel::Snare).pitch - DrumMacros::default().pitch).abs() < 1e-6
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::DrumPitch,
                value: 0.1,
            },
        );
        assert!((e.drum_macros_for(DrumModel::Kick).pitch - 0.1).abs() < 1e-6);
        assert!((e.drum_macros_for(DrumModel::Snare).pitch - 0.1).abs() < 1e-6);
    }

    #[test]
    fn global_adsr_decay_and_sustain_level_apply() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Decay,
                value: 1.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::SustainLevel,
                value: 0.4,
            },
        );
        assert!((e.sustain_level - 0.4).abs() < 1e-6);
        assert!(
            e.decay_sec > 0.5,
            "max decay knob should be long, got {}",
            e.decay_sec
        );
    }

    #[test]
    fn snare_level_survives_kick_trigger_and_kit_wide_pitch() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetDrumMacro {
                model: DrumModel::Snare.index() as u8,
                param: SynthParam::DrumAmp,
                value: 0.92,
            },
        );
        apply_now(
            &mut e,
            Command::NoteOn {
                channel: DRUM_CHANNEL,
                note: 36,
                velocity: 110,
            },
        );
        assert!(
            (e.drum_macros_for(DrumModel::Snare).level - 0.92).abs() < 1e-6,
            "kick note-on must not rewrite snare LEVEL"
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::DrumPitch,
                value: 0.2,
            },
        );
        assert!(
            (e.drum_macros_for(DrumModel::Snare).level - 0.92).abs() < 1e-6,
            "kit-wide pitch must not stamp kick LEVEL onto snare"
        );
        assert!((e.drum_macros_for(DrumModel::Snare).pitch - 0.2).abs() < 1e-6);
        assert!((e.drum_macros_for(DrumModel::Kick).pitch - 0.2).abs() < 1e-6);
    }

    #[test]
    fn playing_loud_snare_does_not_raise_kick_level() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetDrumMacro {
                model: DrumModel::Snare.index() as u8,
                param: SynthParam::DrumAmp,
                value: 0.95,
            },
        );
        apply_now(
            &mut e,
            Command::SetDrumMacro {
                model: DrumModel::Kick.index() as u8,
                param: SynthParam::DrumAmp,
                value: 0.25,
            },
        );
        for velocity in [1u8, 40, 80, 110, 127] {
            apply_now(
                &mut e,
                Command::NoteOn {
                    channel: DRUM_CHANNEL,
                    note: 45, // B6 → snare after A6/B6 swap
                    velocity,
                },
            );
            apply_now(
                &mut e,
                Command::NoteOff {
                    channel: DRUM_CHANNEL,
                    note: 45,
                },
            );
            assert!(
                (e.drum_macros_for(DrumModel::Snare).level - 0.95).abs() < 1e-6,
                "snare LEVEL must stay 0.95 after vel={velocity}"
            );
            assert!(
                (e.drum_macros_for(DrumModel::Kick).level - 0.25).abs() < 1e-6,
                "kick LEVEL must stay 0.25 after snare vel={velocity}, got {}",
                e.drum_macros_for(DrumModel::Kick).level
            );
        }
        apply_now(
            &mut e,
            Command::NoteOn {
                channel: DRUM_CHANNEL,
                note: 36,
                velocity: 20,
            },
        );
        assert!(
            (e.drum_macros_for(DrumModel::Snare).level - 0.95).abs() < 1e-6,
            "soft kick must not pull snare LEVEL down"
        );
        assert!(
            (e.drum_macros_for(DrumModel::Kick).level - 0.25).abs() < 1e-6,
            "kick LEVEL must stay put when kick itself is triggered"
        );
    }

    #[test]
    fn playing_loud_kick_does_not_raise_snare_level() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetDrumMacro {
                model: DrumModel::Kick.index() as u8,
                param: SynthParam::DrumAmp,
                value: 0.9,
            },
        );
        apply_now(
            &mut e,
            Command::SetDrumMacro {
                model: DrumModel::Snare.index() as u8,
                param: SynthParam::DrumAmp,
                value: 0.3,
            },
        );
        for velocity in [30u8, 90, 127] {
            apply_now(
                &mut e,
                Command::NoteOn {
                    channel: DRUM_CHANNEL,
                    note: 36,
                    velocity,
                },
            );
            assert!(
                (e.drum_macros_for(DrumModel::Kick).level - 0.9).abs() < 1e-6,
                "kick LEVEL unchanged at vel={velocity}"
            );
            assert!(
                (e.drum_macros_for(DrumModel::Snare).level - 0.3).abs() < 1e-6,
                "snare LEVEL must not inherit kick's loudness at vel={velocity}"
            );
        }
        apply_now(
            &mut e,
            Command::NoteOn {
                channel: DRUM_CHANNEL,
                note: 45,
                velocity: 100,
            },
        );
        assert!((e.drum_macros_for(DrumModel::Kick).level - 0.9).abs() < 1e-6);
        assert!((e.drum_macros_for(DrumModel::Snare).level - 0.3).abs() < 1e-6);
    }

    #[test]
    fn drum_aftertouch_opens_tone_until_the_pad_lifts() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetDrumMacro {
                model: DrumModel::Kick.index() as u8,
                param: SynthParam::DrumTone,
                value: 0.4,
            },
        );
        apply_now(
            &mut e,
            Command::SetDrumAftertouch {
                model: DrumModel::Kick.index() as u8,
                amount: 0.8,
            },
        );
        assert!((e.drum_macros_for(DrumModel::Kick).tone - 0.4).abs() < 1e-6);
        assert!((e.drum_aftertouch(DrumModel::Kick) - 0.8).abs() < 1e-6);
        assert_eq!(e.drum_aftertouch(DrumModel::Snare), 0.0);
        apply_now(
            &mut e,
            Command::NoteOff {
                channel: DRUM_CHANNEL,
                note: 36,
            },
        );
        assert_eq!(e.drum_aftertouch(DrumModel::Kick), 0.0);
        apply_now(
            &mut e,
            Command::SetDrumAftertouch {
                model: DrumModel::Kick.index() as u8,
                amount: 1.0,
            },
        );
        apply_now(
            &mut e,
            Command::StopRepeat {
                owner: crate::hw_repeat_owner(36),
            },
        );
        assert_eq!(e.drum_aftertouch(DrumModel::Kick), 0.0);
    }

    fn energy(buf: &[f32]) -> f32 {
        buf.iter().map(|s| s * s).sum()
    }

    fn launch_held_clip(e: &mut JamboxEngine, note: u8, tone: f32) {
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note,
                    velocity: 120,
                },
            }],
            PPQ * 8,
        );
        let slot = e.sequencer_mut().slot_mut(0).unwrap();
        slot.set_clip(Some(clip));
        slot.set_playback_tone(tone);
        apply_now(
            e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );
    }

    fn render_blocks(e: &mut JamboxEngine, blocks: usize) -> f32 {
        let mut midi = MidiOutSink::new();
        let mut last = 0.0;
        for _ in 0..blocks {
            let mut buf = vec![0.0f32; 2048];
            e.render(&mut buf, &[], &mut midi);
            last = energy(&buf);
        }
        last
    }

    #[test]
    fn library_preview_reaches_stereo_output() {
        let mut e = engine();
        // Stereo interleaved PCM at unity-ish amplitude.
        let pcm = std::sync::Arc::new(vec![0.8f32; 4096]);
        e.track_preview.load_and_play(pcm);
        let mut midi = MidiOutSink::new();
        let mut buf = vec![0.0f32; 512];
        e.render(&mut buf, &[], &mut midi);
        let (l, r) = e.last_stereo();
        let peak = l
            .iter()
            .chain(r.iter())
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(
            peak > 0.1,
            "preview must appear on last_stereo (DAC path), peak={peak}"
        );
    }

    #[test]
    fn dj_deck_reaches_stereo_output_and_status() {
        use crate::dj::{DjButton, DjCommand, DjTrack};
        let mut e = engine();
        let track = DjTrack::with_grid(vec![0.5f32; 48_000 * 2], 48_000, None);
        assert!(e
            .set_dj_track(0, Some(std::sync::Arc::new(track)), 7)
            .is_none());
        let play = [ScheduledCommand {
            frame: 0,
            command: Command::Dj(DjCommand::Pad {
                deck: 0,
                button: DjButton::Play,
                down: true,
            }),
        }];
        let mut midi = MidiOutSink::new();
        let mut buf = vec![0.0f32; 512];
        e.render(&mut buf, &play, &mut midi);
        for _ in 0..4 {
            e.render(&mut buf, &[], &mut midi);
        }
        let (l, r) = e.last_stereo();
        let peak = l
            .iter()
            .chain(r.iter())
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.1, "deck A must reach last_stereo, peak={peak}");
        let status = e.status().dj.decks[0];
        assert!(status.loaded && status.playing && status.track_id == 7);
        assert!(status.position_sec > 0.0);
    }

    #[test]
    fn clearing_a_playing_pad_silences_its_held_notes() {
        let mut e = engine();
        launch_held_clip(&mut e, 72, 1.0);
        assert!(render_blocks(&mut e, 1) > 0.1, "pad should be sounding");
        let previous = e.apply_clip_update(0, None, None, Some(1.0), None);
        assert!(previous.is_some());
        // Long enough for the release tail to die out.
        let tail = render_blocks(&mut e, 400);
        assert!(
            tail < 1e-4,
            "CLEAR must release the note the cleared clip was holding, e={tail}"
        );
    }

    #[test]
    fn replacing_a_playing_clip_releases_its_held_notes() {
        let mut e = engine();
        launch_held_clip(&mut e, 72, 1.0);
        assert!(render_blocks(&mut e, 1) > 0.1);
        let empty = Box::new(Clip::new(Vec::new(), PPQ));
        let _ = e.apply_clip_update(0, Some(empty), None, None, None);
        assert!(render_blocks(&mut e, 400) < 1e-4);
    }

    #[test]
    fn clearing_one_pad_leaves_other_pads_sounding() {
        let mut e = engine();
        launch_held_clip(&mut e, 72, 1.0);
        let other = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 120,
                },
            }],
            PPQ * 8,
        );
        e.sequencer_mut().slot_mut(1).unwrap().set_clip(Some(other));
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 1,
                quantize: Quantize::Off,
            },
        );
        render_blocks(&mut e, 1);
        let _ = e.apply_clip_update(0, None, None, Some(1.0), None);
        assert!(
            render_blocks(&mut e, 50) > 0.1,
            "pad 2 keeps playing after pad 1 is cleared"
        );
    }

    #[test]
    fn live_tone_knob_does_not_rewrite_a_clip_loop() {
        let mut clip_only = engine();
        launch_held_clip(&mut clip_only, 72, 1.0);
        apply_now(
            &mut clip_only,
            Command::SetSynth {
                param: SynthParam::Tone,
                value: 1.0,
            },
        );
        let mut bright = vec![0.0f32; 2048];
        let mut midi = MidiOutSink::new();
        // Warm past the attack so consecutive blocks sit at sustain.
        for _ in 0..4 {
            clip_only.render(&mut bright, &[], &mut midi);
        }
        bright.fill(0.0);
        clip_only.render(&mut bright, &[], &mut midi);
        apply_now(
            &mut clip_only,
            Command::SetSynth {
                param: SynthParam::Tone,
                value: 0.0,
            },
        );
        let mut dark = vec![0.0f32; 2048];
        clip_only.render(&mut dark, &[], &mut midi);
        let bright_e = energy(&bright);
        let dark_e = energy(&dark);
        assert!(bright_e > 0.1, "clip should be audible, e={bright_e}");
        let ratio = dark_e / bright_e.max(1e-9);
        assert!(
            ratio > 0.7 && ratio < 1.4,
            "live tone must not darken a pad/SEQ loop, ratio={ratio}"
        );
    }

    #[test]
    fn live_melody_still_follows_the_tone_knob() {
        let mut bright = engine();
        let mut dark = engine();
        for (e, tone) in [(&mut bright, 1.0), (&mut dark, 0.0)] {
            apply_now(
                e,
                Command::SetSynth {
                    param: SynthParam::Tone,
                    value: tone,
                },
            );
            apply_now(
                e,
                Command::NoteOn {
                    channel: 0,
                    note: 72,
                    velocity: 127,
                },
            );
        }
        let mut bright_buf = vec![0.0f32; 2048];
        let mut dark_buf = vec![0.0f32; 2048];
        let mut midi = MidiOutSink::new();
        bright.render(&mut bright_buf, &[], &mut midi);
        dark.render(&mut dark_buf, &[], &mut midi);
        let bright_e = energy(&bright_buf);
        let dark_e = energy(&dark_buf);
        assert!(
            dark_e < bright_e * 0.55,
            "live melody should darken with tone, bright={bright_e} dark={dark_e}"
        );
    }

    #[test]
    fn clip_note_off_does_not_kill_a_live_melody_on_the_same_key() {
        let mut e = engine();
        launch_held_clip(&mut e, 60, 1.0);
        apply_now(
            &mut e,
            Command::NoteOn {
                channel: 0,
                note: 60,
                velocity: 127,
            },
        );
        let mut midi = MidiOutSink::new();
        let mut out = vec![0.0f32; 512];
        e.render(&mut out, &[], &mut midi);
        assert!(e.status().active_voices >= 2);

        apply_now(
            &mut e,
            Command::ClipNoteOff {
                channel: 0,
                note: 60,
            },
        );
        for _ in 0..64 {
            out.iter_mut().for_each(|s| *s = 0.0);
            e.render(&mut out, &[], &mut midi);
        }
        assert_eq!(
            e.status().active_voices,
            1,
            "live melody should keep sounding after the pad note ends"
        );
        assert!(peak(&out) > 0.01);
    }

    #[test]
    fn baked_clip_tone_stays_dark_when_live_tone_opens() {
        let mut e = engine();
        launch_held_clip(&mut e, 84, 0.0);
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Tone,
                value: 1.0,
            },
        );
        let mut baked_dark = vec![0.0f32; 2048];
        let mut midi = MidiOutSink::new();
        e.render(&mut baked_dark, &[], &mut midi);

        let mut open = engine();
        launch_held_clip(&mut open, 84, 1.0);
        apply_now(
            &mut open,
            Command::SetSynth {
                param: SynthParam::Tone,
                value: 1.0,
            },
        );
        let mut baked_open = vec![0.0f32; 2048];
        open.render(&mut baked_open, &[], &mut midi);
        assert!(
            energy(&baked_dark) < energy(&baked_open) * 0.55,
            "a pad written dark should stay darker than an open take"
        );
    }

    fn load_locked_clip(e: &mut JamboxEngine, voice: ClipVoice) {
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 72,
                    velocity: 120,
                },
            }],
            PPQ * 8,
        );
        let _ = e.apply_clip_update(
            0,
            Some(Box::new(clip)),
            Some(LaunchMode::Loop),
            None,
            Some(voice),
        );
        apply_now(
            e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );
    }

    fn correlate(a: &[f32], b: &[f32]) -> f32 {
        let n = a.len().min(b.len());
        let mut acc = 0.0;
        let mut na = 0.0;
        let mut nb = 0.0;
        for i in 0..n {
            acc += a[i] * b[i];
            na += a[i] * a[i];
            nb += b[i] * b[i];
        }
        acc / (na.sqrt() * nb.sqrt()).max(1e-9)
    }

    #[test]
    fn locked_clip_keeps_baked_morph_when_live_morph_moves() {
        let saw_voice = ClipVoice {
            locked: true,
            morph_a: 2,
            morph_b: 2,
            morph: 0.0,
            tone: 1.0,
            ..ClipVoice::default()
        };

        let mut locked = engine();
        apply_now(&mut locked, Command::SetMorphPair { a: 0, b: 0 });
        apply_now(
            &mut locked,
            Command::SetSynth {
                param: SynthParam::Morph,
                value: 0.0,
            },
        );
        load_locked_clip(&mut locked, saw_voice);
        let mut locked_buf = vec![0.0f32; 2048];
        let mut midi = MidiOutSink::new();
        locked.render(&mut locked_buf, &[], &mut midi);

        let mut sine = engine();
        apply_now(&mut sine, Command::SetMorphPair { a: 0, b: 0 });
        apply_now(
            &mut sine,
            Command::SetSynth {
                param: SynthParam::Morph,
                value: 0.0,
            },
        );
        launch_held_clip(&mut sine, 72, 1.0);
        let mut sine_buf = vec![0.0f32; 2048];
        sine.render(&mut sine_buf, &[], &mut midi);

        let mut saw = engine();
        apply_now(&mut saw, Command::SetMorphPair { a: 2, b: 2 });
        apply_now(
            &mut saw,
            Command::SetSynth {
                param: SynthParam::Morph,
                value: 0.0,
            },
        );
        launch_held_clip(&mut saw, 72, 1.0);
        let mut saw_buf = vec![0.0f32; 2048];
        saw.render(&mut saw_buf, &[], &mut midi);

        assert!(
            correlate(&locked_buf, &saw_buf) > correlate(&locked_buf, &sine_buf),
            "locked pad should keep the saw snapshot, not follow live sine"
        );
    }

    fn pad_render(
        voice: ClipVoice,
        live_pair: (u16, u16),
        live_fx: Option<(u16, FxParam, f32)>,
    ) -> Vec<f32> {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetMorphPair {
                a: live_pair.0,
                b: live_pair.1,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Morph,
                value: 0.0,
            },
        );
        if let Some((i, param, v)) = live_fx {
            apply_now(
                &mut e,
                Command::SetFx {
                    target: FxTarget::Voice(i),
                    param,
                    value: v,
                },
            );
        }
        load_locked_clip(&mut e, voice);
        let mut midi = MidiOutSink::new();
        let mut buf = vec![0.0f32; 2048];
        for _ in 0..6 {
            e.render(&mut buf, &[], &mut midi);
        }
        buf
    }

    fn saw_voice(locked: bool) -> ClipVoice {
        ClipVoice {
            locked,
            morph_a: 2,
            morph_b: 2,
            morph: 0.0,
            tone: 1.0,
            ..ClipVoice::default()
        }
    }

    #[test]
    fn follow_pad_tracks_live_morph_while_lock_keeps_its_snapshot() {
        let live_sine = (0, 0);
        let follow = pad_render(saw_voice(false), live_sine, None);
        let lock = pad_render(saw_voice(true), live_sine, None);
        let sine_ref = pad_render(
            ClipVoice {
                locked: true,
                morph_a: 0,
                morph_b: 0,
                ..ClipVoice::default()
            },
            live_sine,
            None,
        );
        assert!(
            correlate(&follow, &sine_ref) > 0.99,
            "FOLLOW plays the live sine"
        );
        assert!(
            correlate(&lock, &sine_ref) < 0.9,
            "LOCK keeps its recorded saw"
        );
    }

    #[test]
    fn follow_pad_hears_live_voice_fx_but_lock_does_not() {
        let drive = Some((0, FxParam::Drive, 1.0));
        let follow_dry = pad_render(saw_voice(false), (0, 0), None);
        let follow_fx = pad_render(saw_voice(false), (0, 0), drive);
        let lock_dry = pad_render(saw_voice(true), (0, 0), None);
        let lock_fx = pad_render(saw_voice(true), (0, 0), drive);
        assert!(
            correlate(&follow_dry, &follow_fx) < 0.99,
            "live Kaoss / voice FX must reach a FOLLOW pad"
        );
        assert!(
            correlate(&lock_dry, &lock_fx) > 0.9999,
            "live Kaoss / voice FX must not reach a LOCKED pad"
        );
    }

    fn drift_crossings(locked: bool) -> (usize, usize) {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Release,
                value: 1.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::ReleaseDrift,
                value: 0.5,
            },
        );
        let clip = Clip::new(
            vec![
                ClipEvent {
                    tick: 0,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 57,
                        velocity: 120,
                    },
                },
                ClipEvent {
                    tick: 192,
                    kind: ClipEventKind::NoteOff {
                        channel: 0,
                        note: 57,
                    },
                },
            ],
            PPQ * 4,
        );
        let voice = ClipVoice {
            locked,
            release_drift: Some(1.0),
            ..ClipVoice::default()
        };
        let _ = e.apply_clip_update(
            0,
            Some(Box::new(clip)),
            Some(LaunchMode::Loop),
            None,
            Some(voice),
        );
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );
        let mut midi = MidiOutSink::new();
        let mut block = vec![0.0f32; 1024];
        for _ in 0..5 {
            e.render(&mut block, &[], &mut midi);
        }
        let mut early = vec![0.0f32; 1024];
        e.render(&mut early, &[], &mut midi);
        let mut late = vec![0.0f32; 1024];
        for _ in 0..20 {
            e.render(&mut late, &[], &mut midi);
        }
        (zero_crossings(&early).max(1), zero_crossings(&late))
    }

    #[test]
    fn follow_pad_uses_live_drift_but_lock_keeps_the_recorded_one() {
        let (z0, z1) = drift_crossings(true);
        assert!(z1 > z0 + z0 / 3, "LOCK keeps drifting up, {z0} -> {z1}");
        let (z0, z1) = drift_crossings(false);
        assert!(
            z1 <= z0 + z0 / 3,
            "FOLLOW with the live DRIFT slider centered must not drift, {z0} -> {z1}"
        );
    }

    #[test]
    fn seq_clip_uses_clip_insert_even_when_not_locked() {
        let mut e = engine();
        let voice = ClipVoice {
            locked: false,
            morph_a: 0,
            morph_b: 0,
            delay_mix: 0.75,
            ..ClipVoice::default()
        };
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 120,
                },
            }],
            PPQ * 4,
        );
        let _ = e.apply_clip_update(
            SEQ_CLIP_SLOT as usize,
            Some(Box::new(clip)),
            Some(LaunchMode::Loop),
            None,
            Some(voice),
        );
        apply_now(
            &mut e,
            Command::SetFx {
                target: FxTarget::Clip(SEQ_CLIP_SLOT),
                param: FxParam::DelayMix,
                value: 0.75,
            },
        );
        apply_now(
            &mut e,
            Command::SetFx {
                target: FxTarget::Voice(0),
                param: FxParam::DelayMix,
                value: 0.0,
            },
        );
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: SEQ_CLIP_SLOT,
                quantize: Quantize::Off,
            },
        );
        assert!(
            (e.clip_fx[SEQ_CLIP_SLOT as usize].params().delay_mix - 0.75).abs() < 1e-6,
            "SEQ insert must be independent of live voice FX"
        );
    }

    #[test]
    fn locked_clip_fx_ignores_live_voice_fx() {
        let mut e = engine();
        let voice = ClipVoice {
            locked: true,
            morph_a: 0,
            morph_b: 0,
            delay_mix: 0.8,
            ..ClipVoice::default()
        };
        load_locked_clip(&mut e, voice);
        apply_now(
            &mut e,
            Command::SetFx {
                target: FxTarget::Voice(0),
                param: FxParam::DelayMix,
                value: 0.0,
            },
        );
        assert!(
            (e.clip_fx[0].params().delay_mix - 0.8).abs() < 1e-6,
            "live voice FX must not rewrite a locked pad insert"
        );
        assert!(e.voice_fx[0].params().delay_mix < 0.01);
    }

    #[test]
    fn pad_keeps_baked_drift_when_the_live_slider_is_centered() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::Release,
                value: 1.0,
            },
        );
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::ReleaseDrift,
                value: 0.5,
            },
        );
        let clip = Clip::new(
            vec![
                ClipEvent {
                    tick: 0,
                    kind: ClipEventKind::NoteOn {
                        channel: 0,
                        note: 57,
                        velocity: 120,
                    },
                },
                ClipEvent {
                    tick: 192,
                    kind: ClipEventKind::NoteOff {
                        channel: 0,
                        note: 57,
                    },
                },
            ],
            PPQ * 4,
        );
        let voice = ClipVoice {
            locked: true,
            release_drift: Some(1.0),
            ..ClipVoice::default()
        };
        let _ = e.apply_clip_update(
            0,
            Some(Box::new(clip)),
            Some(LaunchMode::Loop),
            None,
            Some(voice),
        );
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );
        let mut midi = MidiOutSink::new();
        let mut block = vec![0.0f32; 1024];
        for _ in 0..5 {
            e.render(&mut block, &[], &mut midi);
        }
        let mut early = vec![0.0f32; 1024];
        e.render(&mut early, &[], &mut midi);
        let mut late = vec![0.0f32; 1024];
        for _ in 0..20 {
            e.render(&mut late, &[], &mut midi);
        }
        let z0 = zero_crossings(&early).max(1);
        let z1 = zero_crossings(&late);
        assert!(
            z1 > z0 + z0 / 3,
            "saved pad drift should rise while the live slider is centered, crossings {z0} → {z1}"
        );
    }

    fn zero_crossings(buf: &[f32]) -> usize {
        buf.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    }

    #[test]
    fn fm_baked_clip_plays_fm_even_when_live_fm_is_off() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmEnable,
                value: 0.0,
            },
        );
        let clip = Clip::new(
            vec![ClipEvent {
                tick: 0,
                kind: ClipEventKind::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 120,
                },
            }],
            PPQ * 4,
        );
        e.apply_clip_update(
            0,
            Some(Box::new(clip)),
            Some(LaunchMode::Loop),
            Some(0.8),
            Some(ClipVoice {
                fm: true,
                tone: 0.8,
                ..ClipVoice::default()
            }),
        );
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: 0,
                quantize: Quantize::Off,
            },
        );
        let mut out = vec![0.0f32; 4096];
        let mut midi = MidiOutSink::new();
        for _ in 0..3 {
            e.render(&mut out, &[], &mut midi);
        }
        assert!(
            e.fm.active_count() >= 1,
            "baked-FM clip should route melody through FM"
        );
        assert!(
            e.voices.active_count() == 0,
            "baked-FM clip should not start wavetable clip voices"
        );
        assert!(energy(&out) > 0.01);
    }

    #[test]
    fn fm_enable_does_not_reroute_or_kill_a_clip() {
        let mut e = engine();
        launch_held_clip(&mut e, 72, 1.0);
        let mut out = vec![0.0f32; 1024];
        let mut midi = MidiOutSink::new();
        e.render(&mut out, &[], &mut midi);
        assert!(e.voices.active_count() >= 1);
        apply_now(
            &mut e,
            Command::SetSynth {
                param: SynthParam::FmEnable,
                value: 1.0,
            },
        );
        out.iter_mut().for_each(|s| *s = 0.0);
        e.render(&mut out, &[], &mut midi);
        assert!(
            e.voices.active_count() >= 1,
            "entering FM must not release a playing pad"
        );
        assert_eq!(e.fm.active_count(), 0, "pad notes must not jump to FM");
        assert!(peak(&out) > 0.01);
    }

    #[test]
    fn arp_swallows_the_held_root_and_emits_the_pattern() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetArp {
                enabled: true,
                latch: true,
                order: crate::ArpOrder::Order.as_u8(),
                division: crate::ArpDivision::Quarter.as_u8(),
                octaves: 0,
                gate: 64,
                capture: true,
            },
        );
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 60,
                velocity: 120,
            })],
            &mut midi,
        );
        assert!(
            e.status().arp_enabled,
            "arp should report enabled after a root"
        );
        assert!(
            e.status().active_voices >= 1,
            "first arp step should sound immediately"
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOff {
                channel: 0,
                note: 60,
            })],
            &mut midi,
        );
        assert!(
            e.status().arp_latched,
            "release must keep a latched arp running"
        );
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 62,
                velocity: 120,
            })],
            &mut midi,
        );
        assert_eq!(e.status().arp_root, 62);
    }

    #[test]
    fn arp_capture_off_keeps_latched_pattern_unchanged() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetArp {
                enabled: true,
                latch: true,
                order: crate::ArpOrder::Order.as_u8(),
                division: crate::ArpDivision::Quarter.as_u8(),
                octaves: 0,
                gate: 64,
                capture: true,
            },
        );
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 64,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 67,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::NoteOff {
                    channel: 0,
                    note: 60,
                }),
                ScheduledCommand::now(Command::NoteOff {
                    channel: 0,
                    note: 64,
                }),
                ScheduledCommand::now(Command::NoteOff {
                    channel: 0,
                    note: 67,
                }),
            ],
            &mut midi,
        );
        assert!(e.status().arp_latched);
        let root = e.status().arp_root;
        let steps = e.status().arp_steps;
        let len = e.status().arp_len;
        apply_now(
            &mut e,
            Command::SetArp {
                enabled: true,
                latch: true,
                order: crate::ArpOrder::Order.as_u8(),
                division: crate::ArpDivision::Quarter.as_u8(),
                octaves: 0,
                gate: 64,
                capture: false,
            },
        );
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 62,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 65,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 69,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert_eq!(e.status().arp_root, root, "capture off must not retarget root");
        assert_eq!(e.status().arp_len, len);
        assert_eq!(
            &e.status().arp_steps[..len as usize],
            &steps[..len as usize],
            "capture off must not rewrite steps"
        );
        assert!(
            e.status().arp_latched && e.status().arp_enabled,
            "latched playback must keep running"
        );
    }

    #[test]
    fn arp_does_not_thru_the_root_as_a_block_chord() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetArp {
                enabled: true,
                latch: false,
                order: crate::ArpOrder::Up.as_u8(),
                division: crate::ArpDivision::Quarter.as_u8(),
                octaves: 0,
                gate: 40,
                capture: true,
            },
        );
        let mut out = vec![0.0f32; 256];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 60,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 64,
                    velocity: 120,
                }),
                ScheduledCommand::now(Command::NoteOn {
                    channel: 0,
                    note: 67,
                    velocity: 120,
                }),
            ],
            &mut midi,
        );
        assert!(
            e.status().active_voices <= 1,
            "authored arp is monophonic — roots must not stack as a chord"
        );
    }

    #[test]
    fn arp_unlatched_release_turns_the_voice_off() {
        let mut e = engine();
        apply_now(
            &mut e,
            Command::SetArp {
                enabled: true,
                latch: false,
                order: crate::ArpOrder::Up.as_u8(),
                division: crate::ArpDivision::Quarter.as_u8(),
                octaves: 0,
                gate: 90,
                capture: true,
            },
        );
        let mut out = vec![0.0f32; 256];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 60,
                velocity: 120,
            })],
            &mut midi,
        );
        assert!(e.voices.held_count() >= 1, "root should start the arp");
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOff {
                channel: 0,
                note: 60,
            })],
            &mut midi,
        );
        assert_eq!(
            e.voices.held_count(),
            0,
            "unlatched lift must release the sounding arp step"
        );
        assert!(!e.status().arp_latched);
    }

    #[test]
    fn seq_cue_beep_is_master_sine_not_a_drum_voice() {
        let mut e = engine();
        apply_now(&mut e, Command::SetSeqCueBeep { enabled: true });
        let clip = Clip::new(
            vec![ClipEvent {
                tick: PPQ,
                kind: ClipEventKind::NoteOn {
                    channel: DRUM_CHANNEL,
                    note: 36,
                    velocity: 100,
                },
            }],
            PPQ * 4,
        );
        let slot = e.sequencer_mut().slot_mut(SEQ_CLIP_SLOT as usize).unwrap();
        slot.set_clip(Some(clip));
        slot.set_mode(LaunchMode::Loop);
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: SEQ_CLIP_SLOT,
                quantize: Quantize::Off,
            },
        );
        let mut midi = MidiOutSink::new();
        let mut buf = vec![0.0f32; 4096];
        e.render(&mut buf, &[], &mut midi);
        assert!(
            energy(&buf) > 1e-6,
            "loop-start cue should be audible on the master bus"
        );
        assert_eq!(
            e.status().active_drums,
            0,
            "cue must not trigger a kit voice (e.g. clave)"
        );
    }

    #[test]
    fn seq_clip_sixteenth_clave_is_even_across_loop_passes() {
        use crate::repeat::RepeatDivision;
        let mut e = engine();
        let sixteenth = PPQ / 4;
        let bar = PPQ * 4;
        let events: Vec<ClipEvent> = (0..16)
            .map(|i| ClipEvent {
                tick: i * sixteenth,
                kind: ClipEventKind::NoteOn {
                    channel: DRUM_CHANNEL,
                    note: 50,
                    velocity: 110,
                },
            })
            .collect();
        let clip = Clip::new(events, bar);
        let slot = e.sequencer_mut().slot_mut(SEQ_CLIP_SLOT as usize).unwrap();
        slot.set_clip(Some(clip));
        slot.set_mode(LaunchMode::Loop);
        apply_now(
            &mut e,
            Command::StartRepeat {
                owner: crate::hw_repeat_owner(50),
                channel: DRUM_CHANNEL,
                note: 50,
                velocity: 110,
                division: RepeatDivision::Sixteenth,
            },
        );
        apply_now(&mut e, Command::StopAllRepeats);
        apply_now(
            &mut e,
            Command::LaunchClip {
                slot: SEQ_CLIP_SLOT,
                quantize: Quantize::Off,
            },
        );
        let bar_samples = e.transport().samples_per_beat() as u64 * 4;
        let launch_skip = e.transport().samples_per_beat() as u64 * 4;
        let mut pos = 0u64;
        while pos < launch_skip {
            let block = 512u32.min((launch_skip - pos) as u32);
            let mut buf = vec![0.0f32; block as usize];
            e.render(&mut buf, &[], &mut MidiOutSink::new());
            pos += block as u64;
        }
        let mut pass_energy = Vec::new();
        for _ in 0..4 {
            let mut acc = 0.0f32;
            let mut samples = 0u64;
            while samples < bar_samples {
                let mut buf = vec![0.0f32; 512];
                e.render(&mut buf, &[], &mut MidiOutSink::new());
                acc += energy(&buf);
                samples += 512;
            }
            pass_energy.push(acc);
        }
        for pair in pass_energy.windows(2) {
            let hi = pair[0].max(pair[1]).max(1e-12);
            let lo = pair[0].min(pair[1]).max(1e-12);
            assert!(
                hi / lo < 1.12,
                "each loop pass should carry the same 1/16 clave grid, got {pass_energy:?}"
            );
        }
    }

    #[test]
    fn wire_ch1_pad_number_does_not_hit_kit() {
        let mut e = engine();
        let mut out = vec![0.0f32; 512];
        let mut midi = MidiOutSink::new();
        e.render(
            &mut out,
            &[ScheduledCommand::now(Command::NoteOn {
                channel: 0,
                note: 40,
                velocity: 110,
            })],
            &mut midi,
        );
        assert_eq!(e.status().active_drums, 0);
        assert!(peak(&out) > 0.0, "ch1 pad-number note should still sound");
    }

    fn set_synth(param: SynthParam, value: f32) -> ScheduledCommand {
        ScheduledCommand::now(Command::SetSynth { param, value })
    }

    #[test]
    fn space_params_unpack_to_the_right_control() {
        use crate::space::{pack_space_param, SPACE_PARAM_COUNT};
        let mut e = engine();
        for index in 0..SPACE_PARAM_COUNT {
            for unit in [0.0f32, 0.3, 0.49, 0.51, 0.7, 1.0] {
                apply_now(
                    &mut e,
                    Command::SetSynth {
                        param: SynthParam::SpaceParam,
                        value: pack_space_param(index, unit),
                    },
                );
                let got = e.space.params().get(index);
                assert!(
                    (got - unit).abs() < 1e-3,
                    "space param {index}: sent {unit}, engine has {got}"
                );
            }
        }
    }

    #[test]
    fn space_places_keys_on_the_side_it_names() {
        use crate::space::{pack_space_param, SPACE_UI_AZIM, SPACE_UI_ROOM};
        for (azim, right_louder) in [(0.75f32, true), (0.25, false)] {
            let mut e = engine();
            let mut out = vec![0.0f32; 512];
            let mut midi = MidiOutSink::new();
            e.render(
                &mut out,
                &[
                    set_synth(SynthParam::SpaceEnable, 1.0),
                    set_synth(
                        SynthParam::SpaceParam,
                        pack_space_param(SPACE_UI_AZIM, azim),
                    ),
                    set_synth(SynthParam::SpaceParam, pack_space_param(SPACE_UI_ROOM, 0.0)),
                    ScheduledCommand::now(Command::NoteOn {
                        channel: 0,
                        note: 60,
                        velocity: 120,
                    }),
                ],
                &mut midi,
            );
            let (mut el, mut er) = (0.0f32, 0.0f32);
            for _ in 0..16 {
                e.render(&mut out, &[], &mut midi);
                let (l, r) = e.last_stereo();
                el += l.iter().map(|v| v * v).sum::<f32>();
                er += r.iter().map(|v| v * v).sum::<f32>();
            }
            let ild_db = 10.0 * (er.max(1e-12) / el.max(1e-12)).log10();
            assert!(el + er > 1e-3, "keys must speak in 3D SPACE");
            if right_louder {
                assert!(
                    ild_db > 6.0,
                    "azim {azim}: right should be louder, ILD {ild_db:.1} dB"
                );
            } else {
                assert!(
                    ild_db < -6.0,
                    "azim {azim}: left should be louder, ILD {ild_db:.1} dB"
                );
            }
        }
    }
}
