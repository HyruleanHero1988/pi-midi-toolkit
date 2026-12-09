//! Command application: notes, clips, synth/FX parameters.

use midi_core::MidiEvent;

use super::{
    map_exp_time, tone_lfo_hz_from_unit, JamboxEngine, MidiOutSink,
    ATTACK_SEC_MIN, ATTACK_SEC_MAX, DECAY_SEC_MIN, DECAY_SEC_MAX,
    RELEASE_SEC_MIN, RELEASE_SEC_MAX,
};
use crate::arp::ArpOrder;
use crate::clip::{LaunchMode, MAX_CLIPS, SEQ_KAOSS_MIX_SLOT, SEQ_CLIP_SLOT};
use crate::command::{
    Command, EmitMode, FxParam, FxTarget, ScheduledCommand, SynthParam, MAX_BLOCK_COMMANDS,
};
use crate::drums::DrumModel;
use crate::engines::{ClipperEngineId, KeysBackend};
use crate::fx::FxParams;
use crate::kaoss::{unpack_xy, TouchDelta};
use crate::mix::MixSource;
use crate::punch::PunchSource;
use crate::transport::Quantize;
use crate::DRUM_CHANNEL;

impl JamboxEngine {
    pub(in crate::engine) fn apply(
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
    }

    fn start_touch_note(&mut self, channel: u8, note: u8, velocity: u8) {
        self.sound_on(channel, note, velocity, MixSource::Live);
    }

    pub(in crate::engine) fn apply_touch_delta(&mut self, delta: TouchDelta) {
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

    pub(in crate::engine) fn clip_touch_up(&mut self, owner: u32, _slot: u8) {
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
    /// Apply control commands without rendering a block. The dry-input path
    /// uses this so bypass can be turned off without waiting for a render.
    pub fn apply_scheduled(&mut self, commands: &[ScheduledCommand], midi_out: &mut MidiOutSink) {
        let absolute = self.transport.position();
        for cmd in commands.iter().take(MAX_BLOCK_COMMANDS) {
            self.apply(cmd.command, absolute, cmd.frame, midi_out);
        }
    }
    fn set_synth(&mut self, param: SynthParam, value: f32) {
        let unit = value.clamp(0.0, 1.0);
        match param {
            SynthParam::Morph => self.bank.set_morph(unit),
            SynthParam::Tone => self.tone = unit,
            SynthParam::Level => self.level = unit,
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
            SynthParam::DrumTone => self.drums.map_macros_all(|m| m.tone = unit),
            SynthParam::DrumAmp => self.drums.map_macros_all(|m| m.level = unit),
            SynthParam::DrumLevel => self.drum_level = unit,
            SynthParam::InputLevel => self.input_level = unit,
            SynthParam::Sweep => self.sweep = unit,
            SynthParam::Width => self.stereo_width = unit,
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
                self.clipper.set_param(index, unit);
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
        let slot = match target {
            FxTarget::Voice(i) => self.voice_fx.get_mut(i as usize),
            FxTarget::Drum(i) => self.drum_fx.get_mut(i as usize),
            FxTarget::DrumGroup => Some(&mut self.drum_group_fx),
            FxTarget::Bus => Some(&mut self.bus_fx),
            FxTarget::Clip(i) => self.clip_fx.get_mut(i as usize),
        };
        let Some(slot) = slot else { return };
        let mut params = slot.params();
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
        slot.set_params(params);
    }
}
