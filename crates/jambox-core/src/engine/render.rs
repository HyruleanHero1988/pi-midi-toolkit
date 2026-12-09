//! Block render path: timeline split and per-span DSP.

use midi_core::MidiEvent;

use super::{
    flush_clip_fx_tails, flush_fx_tails, mix_group_fx, JamboxEngine, MidiOutSink, MAX_BLOCK,
    OUTPUT_MAKEUP, DRUM_BUS_GAIN,
};
use crate::command::{Command, ScheduledCommand, MAX_BLOCK_COMMANDS};
use crate::clip::{ClipEventKind, SEQ_CLIP_SLOT};
use crate::repeat::MAX_REPEAT_EVENTS_PER_BLOCK;
use crate::voice::{VoiceContext, MAX_VOICES};

    /// Render one block. Allocation-free: every buffer was sized in `new`.
impl JamboxEngine {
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
        };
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
}
