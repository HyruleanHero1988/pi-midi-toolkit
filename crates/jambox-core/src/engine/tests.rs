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
