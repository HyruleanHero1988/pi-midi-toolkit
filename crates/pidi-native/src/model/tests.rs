//! Unit tests for [`super::NativeModel`].

#[cfg(test)]
mod tests {
    use super::*;
    use jambox_protocol::Request;
    use crate::client::Outbox;
    use jambox_protocol::Request;

    fn model_on_kaoss() -> NativeModel {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model
    }

    #[test]
    fn kaoss_note_at_tracks_pad_x() {
        let model = NativeModel::new();
        let left = model.kaoss_note_at(0.05);
        let right = model.kaoss_note_at(0.95);
        assert_ne!(
            left, right,
            "left and right edges should map to different notes"
        );
        assert_eq!(
            kaoss_ui::midi_note_label(left),
            format!(
                "{}{}",
                jambox_core::NOTE_NAMES[(left % 12) as usize],
                (left as i32 / 12) - 1
            )
        );
    }

    #[test]
    fn octave_picker_allows_c8_one_octave() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.kaoss_picker = Some(KaossPicker::Octave);
        model.apply_kaoss_picker(7, &mut out); // C8
        assert_eq!(model.kaoss_root_midi, 108);
        assert_eq!(kaoss_ui::midi_note_label(model.kaoss_root_midi), "C8");
        model.kaoss_picker = Some(KaossPicker::Octave);
        model.apply_kaoss_picker(8, &mut out); // 1 OCT
        assert_eq!(model.kaoss_octaves, 1);
        assert_eq!(model.kaoss_note_at(0.0), 108);
        assert_eq!(model.kaoss_note_at(1.0), 120);
        model.nudge_kaoss_root_octave(1, &mut out);
        assert_eq!(model.kaoss_root_midi, 108, "C8 is the top start");
        model.nudge_kaoss_root_octave(-1, &mut out);
        assert_eq!(model.kaoss_root_midi, 96);
    }

    #[test]
    fn kaoss_gesture_emits_touch_edges() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(0, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        for i in 0..8 {
            model.finger_move(1, cell.x + 4 + i, cell.y + 4, &mut out);
        }
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(r, Request::Touch { .. })));
    }

    #[test]
    fn kaoss_hold_survives_filter_pad_touch() {
        // HOLD a LEAD note, switch to FILTER, touch the pad — drone must stay.
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Local;
        model.kaoss_hold = true;
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "lead")
            .expect("lead");
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(4, 3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let down = out.take();
        let hold_gesture = down.iter().find_map(|r| match r {
            Request::Touch {
                phase: TouchPhase::Down,
                gesture,
                ..
            } => Some(*gesture),
            _ => None,
        });
        assert!(
            hold_gesture.is_some(),
            "LEAD press should start a touch: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    ..
                }
            )),
            "HOLD lift must not note-off: {lift:?}"
        );
        assert!(model.kaoss_hold_gesture.is_some());

        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "filter")
            .expect("filter");
        let filter_cell = model.layout.kaoss_cell(2, 2);
        model.finger_down(2, filter_cell.x + 4, filter_cell.y + 4, &mut out);
        let fx = out.take();
        assert!(
            fx.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    ..
                }
            )),
            "FILTER press must not release the HOLD drone: {fx:?}"
        );
        assert_eq!(model.kaoss_hold_gesture, hold_gesture);
        assert!(
            fx.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone" || param == "morph"
            )) || fx.iter().any(|r| matches!(r, Request::Fx { .. })),
            "FILTER XY should still drive params: {fx:?}"
        );
    }

    #[test]
    fn kaoss_bend_program_emits_pitch_bend_semis() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend")
            .expect("bend program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Touch top of pad → +12 semis.
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && (*value - 12.0).abs() < 0.5
            )),
            "top of pad should bend +12 semis: {batch:?}"
        );
        // Midline → near 0.
        model.finger_move(1, k.x + k.w / 2, k.y + k.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && value.abs() < 0.5
            )),
            "midline should be near unison: {batch:?}"
        );
        // A few pixels off center still rest in the dead zone.
        let near = k.y + k.h / 2 + (k.h as f32 * 0.03) as i32;
        model.finger_move(1, k.x + k.w / 2, near, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && value.abs() < 1e-3
            )),
            "near-center should stay unison: {batch:?}"
        );
    }

    #[test]
    fn kaoss_bend_holds_while_the_finger_stays_down() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend")
            .expect("bend program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let x = k.x + k.w / 2;
        model.finger_down(1, x, k.y + 4, &mut out);
        out.take();
        assert!(
            model.kaoss_expr_bend > 5.0,
            "top of the pad should leave a held bend, got {}",
            model.kaoss_expr_bend
        );
        let held = model.kaoss_expr_bend;
        model.tick(1.0 / 60.0, &mut out);
        let batch = out.take();
        let tick_bend = batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == "pitch_bend" => Some(*value),
            _ => None,
        });
        let tick_bend = tick_bend.expect(&format!(
            "a finger that stays down must keep sending pitch_bend: {batch:?}"
        ));
        assert!(
            tick_bend.abs() > 1.0 && (tick_bend - held).abs() < 0.5,
            "tick must keep the held bend {held}, got {tick_bend}"
        );
        assert!(
            model.kaoss_touching,
            "tick must not treat the finger as lifted"
        );
        // A new Y, still off the midline (screen quarter → musical Y ~0.75).
        model.finger_move(1, x, k.y + k.h / 4, &mut out);
        let batch = out.take();
        let moved = batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == "pitch_bend" => Some(*value),
            _ => None,
        });
        let moved = moved.expect(&format!("move should update pitch_bend: {batch:?}"));
        assert!(
            moved > 1.0 && (moved - held).abs() > 0.5,
            "a new Y should retune the bend, not clear it (was {held}, now {moved})"
        );
        model.tick(1.0 / 60.0, &mut out);
        let batch = out.take();
        let again = batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == "pitch_bend" => Some(*value),
            _ => None,
        });
        let again = again.expect(&format!(
            "bend must still be sent after the move: {batch:?}"
        ));
        assert!(
            (again - moved).abs() < 0.5 && again.abs() > 1.0,
            "later tick must hold the new bend {moved}, got {again}"
        );
    }

    #[test]
    fn kaoss_bend_vertical_flick_keeps_the_note() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend")
            .expect("bend program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let mid_x = k.x + k.w / 2;
        let n = 15; // default ionian C3..C5
        let drift = (k.w as f32 / n as f32 * 0.2) as i32;
        model.finger_down(1, mid_x, k.y + k.h / 2, &mut out);
        let start_note = model.kaoss_note_at(0.5);
        out.take();
        // Flick to the top with a small X drift — used to hop a scale cell.
        model.finger_move(1, mid_x + drift, k.y + 4, &mut out);
        let batch = out.take();
        let touch_xs: Vec<f32> = batch
            .iter()
            .filter_map(|r| match r {
                Request::Touch { x, .. } => Some(*x),
                _ => None,
            })
            .collect();
        assert!(
            touch_xs
                .iter()
                .all(|&x| model.kaoss_note_at(x) == start_note),
            "vertical flick must stay on {start_note}, touch x={touch_xs:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if kind == "note_on" && *n != start_note
            )),
            "must not retrigger a new scale note: {batch:?}"
        );
    }

    #[test]
    fn kaoss_vib_bottom_rest_does_not_engage() {
        let mut model = NativeModel::new();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vib")
            .expect("vib program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Sit just above the bottom edge — inside the rest dead zone.
        model.finger_down(1, k.x + k.w / 2, k.y + k.h - 6, &mut out);
        assert!(
            model.vibrato_always < 0.01,
            "bottom rest should leave VIB off"
        );
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "vibrato_always" && *value > 0.01
            )),
            "bottom rest must not gate vibrato: {batch:?}"
        );
    }

    #[test]
    fn kaoss_y_move_emits_tone_for_lead() {
        let mut model = model_on_kaoss();
        assert_eq!(kaoss_ui::program(model.kaoss_program).y_param, "tone");
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_move(1, cell.x + 4, cell.y + cell.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone"
            )),
            "Y drag on LEAD should drive synth tone like Tk _emit_xy"
        );
    }

    #[test]
    fn kaoss_vib_y_drives_vibrato_not_tone() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vib")
            .expect("vib program");
        assert_eq!(kaoss_ui::program(model.kaoss_program).y_param, "vib");
        let tone_before = model.synth_params[1];
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 1); // high Y → strong vib
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "vibrato_depth" || param == "vibrato_always"
            )),
            "VIB should emit vibrato params: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone"
            )),
            "VIB must not scrub tone: {batch:?}"
        );
        assert!((model.synth_params[1] - tone_before).abs() < 1e-6);
        assert!(model.vibrato_always > 0.5);
        let saved = model.capture_session();
        assert!(
            (saved.vibrato_depth - 0.5).abs() < 0.01,
            "pad vibrato must not replace the saved wheel depth, got {}",
            saved.vibrato_depth
        );
        assert!(saved.vibrato_always < 0.01);
    }

    #[test]
    fn crushed_kaoss_vibrato_session_restores_the_wheel() {
        let mut model = NativeModel::new();
        let mut s = SessionState::default();
        s.vibrato_always = 0.0;
        s.vibrato_depth = 0.2;
        s.vibrato_rate = 1.0;
        let mut out = Outbox::new();
        model.apply_session(&s, &mut out);
        assert!((model.vibrato_depth - 0.5).abs() < 0.01);
        assert!((model.vibrato_rate - 5.0).abs() < 0.01);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. }
                if param == "vibrato_depth" && (*value - 0.25).abs() < 0.01
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. }
                if param == "vibrato_rate" && (*value - 0.5).abs() < 0.01
        )));
    }

    #[test]
    fn kaoss_wah_y_drives_tone_lfo_rate_not_tone() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah")
            .expect("wah program");
        assert_eq!(kaoss_ui::program(model.kaoss_program).y_param, "tone_lfo");
        let tone_before = model.synth_params[1];
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 6); // top of pad → fast wah
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_rate" && *value > 0.5
            )),
            "WAH Y should emit tone_lfo_rate: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_amount" && *value > 0.5
            )),
            "WAH should arm the tone LFO: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "tone"
            )),
            "WAH must not scrub the sticky tone knob: {batch:?}"
        );
        assert!((model.synth_params[1] - tone_before).abs() < 1e-6);
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_amount" && *value < 0.01
            )),
            "lifting WAH should stop the tone LFO: {lift:?}"
        );
    }

    #[test]
    fn kaoss_wah_hold_keeps_tone_lfo_after_lift() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah")
            .expect("wah program");
        let mut out = Outbox::new();
        model.toggle_kaoss_hold(&mut out);
        let cell = model.layout.kaoss_cell(4, 1); // low Y → slow wah
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            !lift.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_amount" && *value < 0.01
            )),
            "HOLD should keep the wah running after lift: {lift:?}"
        );
    }

    #[test]
    fn kaoss_vib_fx_x_sets_rate_and_y_sets_depth() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vib_fx")
            .expect("vib_fx program");
        let prog = kaoss_ui::program(model.kaoss_program);
        assert!(!prog.note);
        assert_eq!(prog.x_param, Some("vibrato_rate"));
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Right edge, high on the pad: fast rate, deep vibrato.
        model.finger_down(1, k.x + k.w - 8, k.y + 8, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "vibrato_rate" && *value > 0.7
            )),
            "VIB FX X should set vibrato rate: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "vibrato_depth" && *value > 0.5
            )),
            "VIB FX Y should set vibrato depth: {batch:?}"
        );
        assert!(model.vibrato_rate > 7.0, "rate field should track pad X");
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "VIB FX must not start a pad note: {batch:?}"
        );
    }

    #[test]
    fn kaoss_wah_fx_sculpts_without_starting_a_note() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "wah_fx")
            .expect("wah_fx program");
        assert!(!kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(6, 6);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_rate" && *value > 0.5
            )),
            "WAH FX should arm the tone LFO: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "WAH FX must not start a local pad note: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_on"
            )),
            "WAH FX must not emit USB note_on: {batch:?}"
        );
    }

    #[test]
    fn kaoss_bend_fx_bends_without_starting_a_note() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "bend_fx")
            .expect("bend_fx program");
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out); // top → +bend
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "pitch_bend" && *value > 1.0
            )),
            "BEND FX should emit pitch_bend: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "BEND FX must not start a local pad note: {batch:?}"
        );
    }

    #[test]
    fn kaoss_sweep_program_pans_from_pad_x() {
        let mut model = model_on_kaoss();
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "sweep")
            .expect("sweep program");
        assert!(kaoss_ui::program(model.kaoss_program).uses_sweep());
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Far left of the pad → hard left.
        model.finger_down(1, k.x + 4, k.y + k.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sweep" && *value < 0.05
            )),
            "left edge should sweep hard left: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "FX PAN must not start a local pad note: {batch:?}"
        );
        // Far right → hard right.
        model.finger_move(1, k.x + k.w - 4, k.y + k.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sweep" && *value > 0.95
            )),
            "right edge should sweep hard right: {batch:?}"
        );
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sweep" && (*value - 0.5).abs() < 1e-4
            )),
            "lift should return sweep to center: {batch:?}"
        );
    }

    #[test]
    fn kaoss_vib_sends_a_pitch_wheel_wobble() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Both;
        model.vibrato_always = 1.0;
        model.vibrato_depth = 1.0;
        model.vibrato_rate = 8.0;
        let mut out = Outbox::new();
        model.tick(0.05, &mut out);
        let batch = out.take();
        let wheel = batch.iter().find_map(|r| match r {
            Request::MidiEmit {
                kind,
                value: Some(wheel),
                ..
            } if kind == "pitch_bend" => Some(*wheel),
            _ => None,
        });
        let wheel = wheel.expect(&format!("VIB should emit pitch bend: {batch:?}"));
        assert!(
            wheel != 8192,
            "a quarter-cycle of vibrato should leave center, got {wheel}"
        );
    }

    #[test]
    fn gate_multi_touch_survives_first_finger_up() {
        let mut model = model_on_kaoss();
        model.kaoss_gate = 1; // GATE 1/8
        assert!(kaoss_ui::program(model.kaoss_program).note);
        assert!(kaoss_ui::gate(model.kaoss_gate).beats > 0.0);
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(2, 3);
        let b = model.layout.kaoss_cell(9, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        assert_eq!(model.active_fingers(), 2);
        assert!(model.kaoss_touching);
        out.take();
        model.finger_up(1, &mut out);
        assert_eq!(model.active_fingers(), 1);
        assert!(
            model.kaoss_touching,
            "lifting first gated finger must not kill the second"
        );
        // Force gate clock into the on phase and tick.
        model.kaoss_gate_t0 = Some(Instant::now());
        for _ in 0..45 {
            model.tick(1.0 / 60.0, &mut out);
        }
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(r, Request::Touch { .. })),
            "remaining finger should still receive gated touches: {batch:?}"
        );
    }

    #[test]
    fn kaoss_viz_tracks_multiple_fingers() {
        let mut model = model_on_kaoss();
        model.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Glow;
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        for _ in 0..10 {
            model.tick(1.0 / 60.0, &mut out);
        }
        let lit: Vec<_> = model
            .kaoss_glow
            .iter()
            .enumerate()
            .filter(|(_, g)| g.amp > 0.2)
            .collect();
        assert!(
            lit.len() >= 2,
            "each Kaoss contact should drive its own glow bloom: {:?}",
            model.kaoss_glow.iter().map(|g| g.amp).collect::<Vec<_>>()
        );
        let dx = (lit[0].1.xy.0 - lit[1].1.xy.0).abs();
        assert!(
            dx > 0.4,
            "blooms should sit under different pad X positions"
        );

        model.kaoss_viz_style = crate::kaoss_viz::KaossVizStyle::Cells;
        for _ in 0..10 {
            model.tick(1.0 / 60.0, &mut out);
        }
        let left = model.cell(1, 3);
        let right = model.cell(10, 3);
        let mid = model.cell(5, 3);
        let bright = |c: u32| ((c >> 16) & 0xff).max((c >> 8) & 0xff).max(c & 0xff);
        assert!(
            bright(left) > bright(mid) && bright(right) > bright(mid),
            "CELLS should light both fingers, not only the first"
        );
    }

    #[test]
    fn a_snare_can_fire_while_kick_repeats() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Quarter;
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_down(2, snare.x + 4, snare.y + 4, &mut out);
        assert_eq!(model.active_fingers(), 2);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                note: 36,
                phase: RepeatPhase::Down,
                ..
            }
        )));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOn { note: 45, .. })));
        assert!(!batch
            .iter()
            .any(|r| matches!(r, Request::Repeat { note: 45, .. })));
    }

    #[test]
    fn drum_edit_slider_emits_kit_macro() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_edit_open = true;
        model.kit_selected = 4;
        let mut out = Outbox::new();
        let track = model.layout.kit_edit_slider(0);
        model.finger_down(1, track.x + 4, track.y + track.h / 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: Some(0),
                ..
            } if param == "drum_tone"
        )));
        assert!(model.edit_drum_macros()[0] > 0.5);
    }

    #[test]
    fn boot_and_session_load_open_home() {
        let model = NativeModel::new();
        assert_eq!(model.mode, UiMode::Home);

        let mut loaded = NativeModel::new();
        loaded.set_mode(UiMode::Kaoss);
        let mut out = Outbox::new();
        let mut s = SessionState::default();
        s.mode = "kaoss".into();
        loaded.apply_session(&s, &mut out);
        assert_eq!(loaded.mode, UiMode::Home);
        assert_eq!(NativeModel::mode_from_session("kaoss"), UiMode::Kaoss);
        assert_eq!(NativeModel::mode_from_session("home"), UiMode::Home);
    }

    #[test]
    fn nav_changes_mode() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        assert_eq!(model.mode, UiMode::Home);
        let cell = model.layout.nav_jam(3); // Pads
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        assert_eq!(model.mode, UiMode::Pads);
    }

    #[test]
    fn synth_slider_emits_synth_command() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(0);
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                ..
            } if param == "morph"
        )));
    }

    #[test]
    fn synth_tone_slider_ignores_snap_jumps() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(1);
        model.finger_down(1, track.x + track.w / 2, track.y + track.h / 2, &mut out);
        out.take();
        let mid = model.synth_params[1];
        assert!((mid - 0.5).abs() < 0.08, "down on midline, got {mid}");

        // Wild coordinate (lift / capacitive glitch) used to clamp to 1.0.
        model.finger_move(1, track.x + 4, 0, &mut out);
        assert!(
            (model.synth_params[1] - mid).abs() < 1e-4,
            "outside-track jump must not snap tone, got {}",
            model.synth_params[1]
        );

        // A small slide to the right still works.
        model.finger_move(
            1,
            track.x + track.w / 2 + 16,
            track.y + track.h / 2,
            &mut out,
        );
        assert!(
            model.synth_params[1] > mid + 0.02,
            "small slide should raise tone, got {}",
            model.synth_params[1]
        );
    }

    #[test]
    fn five_contacts_are_tracked() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        for i in 0..5 {
            model.finger_down(i, k.x + 20 + i * 40, k.y + 40, &mut out);
        }
        assert_eq!(model.active_fingers(), 5);
        model.finger_down(99, k.x + 100, k.y + 100, &mut out);
        assert_eq!(model.active_fingers(), 5);
    }

    #[test]
    fn kaoss_two_fingers_emit_two_touch_downs() {
        let mut model = model_on_kaoss();
        assert!(kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let batch = out.take();
        let downs: Vec<u32> = batch
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Down,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();
        assert_eq!(
            downs.len(),
            2,
            "each Kaoss contact must start its own engine voice: {batch:?}"
        );
        assert_ne!(downs[0], downs[1]);
        let mut buf = [(0.0, 0.0); MAX_FINGERS];
        assert_eq!(model.copy_kaoss_fingers(&mut buf), 2);
        assert!((buf[0].0 - buf[1].0).abs() > 0.4);
    }

    #[test]
    fn kaoss_lifting_one_finger_leaves_the_other_touch() {
        let mut model = model_on_kaoss();
        assert!(kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let downs: Vec<u32> = out
            .take()
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Down,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();
        assert_eq!(downs.len(), 2);

        model.finger_up(1, &mut out);
        let lift = out.take();
        let ups: Vec<u32> = lift
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Up,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();
        assert_eq!(
            ups,
            vec![downs[0]],
            "lifting finger 1 must not Touch-Up finger 2: {lift:?}"
        );
        let mut buf = [(0.0, 0.0); MAX_FINGERS];
        assert_eq!(model.copy_kaoss_fingers(&mut buf), 1);

        model.finger_up(2, &mut out);
        let end = out.take();
        assert!(end.iter().any(|r| matches!(
            r,
            Request::Touch {
                phase: TouchPhase::Up,
                gesture,
                ..
            } if *gesture == downs[1]
        )));
    }

    #[test]
    fn kaoss_smear_lift_does_not_touch_up_the_held_finger() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let downs: Vec<u32> = out
            .take()
            .iter()
            .filter_map(|r| match r {
                Request::Touch {
                    phase: TouchPhase::Down,
                    gesture,
                    ..
                } => Some(*gesture),
                _ => None,
            })
            .collect();

        model.finger_move(1, b.x + 4, b.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    gesture,
                    ..
                } if *gesture == downs[1]
            )),
            "smear-lift must not send Up for the remaining finger: {lift:?}"
        );
        let mut buf = [(0.0, 0.0); MAX_FINGERS];
        assert_eq!(model.copy_kaoss_fingers(&mut buf), 1);
    }

    #[test]
    fn kaoss_usb_sends_a_note_per_finger() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        let note_a = model.kaoss_note_at(model.layout.kaoss.pad_xy(a.x + 4, a.y + 4).0);
        let note_b = model.kaoss_note_at(model.layout.kaoss.pad_xy(b.x + 4, b.y + 4).0);
        assert_ne!(
            note_a, note_b,
            "the two pad cells must be different pitches"
        );

        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_down(2, b.x + 4, b.y + 4, &mut out);
        let downs = out.take();
        let ons: Vec<u8> = downs
            .iter()
            .filter_map(|r| match r {
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if kind == "note_on" => Some(*n),
                _ => None,
            })
            .collect();
        assert!(
            ons.contains(&note_a) && ons.contains(&note_b),
            "each finger should send its own note-on: {downs:?}"
        );
        assert!(
            downs.iter().all(|r| !matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_off"
            )),
            "the second finger must not silence the first: {downs:?}"
        );

        model.finger_up(2, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if kind == "note_off" && *n == note_b
            )),
            "lifting one finger releases only that pitch: {lift:?}"
        );
        assert!(
            lift.iter().all(|r| !matches!(
                r,
                Request::MidiEmit {
                    kind,
                    note: Some(n),
                    ..
                } if (kind == "note_off" || kind == "note_on") && *n == note_a
            )),
            "the remaining pitch stays held: {lift:?}"
        );
    }

    #[test]
    fn curated_program_pick_stores_absolute_index() {
        let mut model = NativeModel::new();
        model.kaoss_show_all = false;
        // ALL so picker indices match the curated table order used below.
        model.kaoss_prog_filter = KaossProgramFilter::All;
        model.kaoss_picker = Some(KaossPicker::Program);
        let curated: Vec<_> = KAOSS_PROGRAMS
            .iter()
            .enumerate()
            .filter(|(_, p)| p.curated)
            .collect();
        assert!(curated.len() >= 2);
        let (abs_idx, prog) = curated[1];
        let mut out = Outbox::new();
        model.apply_kaoss_picker(1, &mut out);
        assert_eq!(model.kaoss_program, abs_idx);
        assert_eq!(KAOSS_PROGRAMS[model.kaoss_program].id, prog.id);
    }

    #[test]
    fn kaoss_prog_filter_defaults_note_and_persists() {
        let mut model = NativeModel::new();
        assert_eq!(model.kaoss_prog_filter, KaossProgramFilter::Note);
        model.kaoss_prog_filter = KaossProgramFilter::Midi;
        let snap = model.capture_session();
        assert_eq!(snap.kaoss_prog_filter, "midi");
        let mut loaded = NativeModel::new();
        loaded.apply_session(&snap, &mut Outbox::new());
        assert_eq!(loaded.kaoss_prog_filter, KaossProgramFilter::Midi);
        // Filter pick keeps absolute program index when choosing from MIDI list.
        model.kaoss_show_all = true;
        model.kaoss_picker = Some(KaossPicker::Program);
        let mut out = Outbox::new();
        model.apply_kaoss_picker(0, &mut out);
        assert_eq!(kaoss_ui::program(model.kaoss_program).id, "expr");
        assert_eq!(
            kaoss_ui::program(model.kaoss_program).category(),
            kaoss_ui::KaossProgramCategory::Midi
        );
    }

    #[test]
    fn locked_pad_launch_does_not_stomp_live_morph() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[0].empty = false;
        model.phrases[0].voice_locked = true;
        model.phrases[0].morph_a = 2;
        model.phrases[0].morph_b = 3;
        model.phrases[0].morph = 0.25;
        model.phrases[0].length_ticks = 960;
        model.toggle_phrase(0, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .all(|r| !matches!(r, Request::MorphPair { .. })),
            "locked pad playback must not rewrite the live morph: {batch:?}"
        );
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::ClipLaunch { slot: 0, .. })));
    }

    #[test]
    fn seq_record_source_segments_select_voice_filter() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Seq);
        let mut out = Outbox::new();
        assert_eq!(model.seq.record_source, crate::seq::SeqRecordSource::Both);
        let voice = model.layout.seq_rec_source_seg(1);
        assert_eq!(
            model.layout.hit(UiMode::Seq, voice.x + 4, voice.y + 4),
            Hit::SeqRecSource(1)
        );
        model.finger_down(1, voice.x + 4, voice.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.seq.record_source, crate::seq::SeqRecordSource::Voice);
        assert!(model.status_line.contains("voice"));
    }

    #[test]
    fn clip_quantize_button_cycles_launch_grid() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Pads);
        model.phrases[0].empty = false;
        let mut out = Outbox::new();
        let qnt = model.layout.pads_qnt;
        assert_eq!(
            model.layout.hit(UiMode::Pads, qnt.x + 4, qnt.y + 4),
            Hit::ClipQuantize
        );
        model.finger_down(1, qnt.x + 4, qnt.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        assert_eq!(model.clip_quantize, ClipQuantize::Beat);
        assert!(model.settings_picker.is_none());
        model.toggle_phrase(0, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::ClipLaunch {
                slot: 0,
                quantize: Some(q)
            } if q == "beat"
        )));
        let seq_qnt = model.layout.seq_qnt;
        assert_eq!(
            model.layout.hit(UiMode::Seq, seq_qnt.x + 4, seq_qnt.y + 4),
            Hit::ClipQuantize
        );
    }

    #[test]
    fn pad_record_snapshots_voice_and_fx() {
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        model.morph_a = 2;
        model.morph_b = 3;
        model.synth_params[0] = 0.4;
        model.synth_params[1] = 0.25;
        model.fx_voice = [0.1, 0.55, 0.35, 0.2, 0.0, 0.0];
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        let rec = model.layout.pads_rec;
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.pads_recording.is_some());
        model.push_pad_rec_at(true, 0, 60, 100, 0.0);
        model.push_pad_rec_at(false, 0, 60, 0, 0.4);
        model.finger_down(2, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let pad = &model.phrases[0];
        assert!(!pad.empty);
        assert!(pad.voice_locked);
        assert_eq!((pad.morph_a, pad.morph_b), (2, 3));
        assert!((pad.morph - 0.4).abs() < 1e-6);
        assert!((pad.tone - 0.25).abs() < 1e-6);
        assert!((pad.fx_delay_mix - 0.55).abs() < 1e-6);
        assert!((pad.fx_flanger_mix - 0.2).abs() < 1e-6);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipLoad {
                    voice: Some(v),
                    ..
                } if v.locked && v.morph_a == 2 && (v.delay_mix - 0.55).abs() < 1e-6
            )),
            "recorded pad should upload a locked voice snapshot: {batch:?}"
        );
    }

    #[test]
    fn fx_target_routes_to_voice() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Voice;
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(0);
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Voice { index: 0 },
                param,
                ..
            } if param == "drive"
        )));
    }

    #[test]
    fn fx_voice_scope_seq_routes_to_seq_clip_insert() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Voice;
        model.fx_voice_scope = session::VoiceFxScope::Seq;
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(1);
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Voice { .. },
                    ..
                }
            )),
            "SEQ scope must not hit live voice insert"
        );
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Clip { slot },
                param,
                ..
            } if *slot == SEQ_CLIP_SLOT && param == "delay_mix"
        )));
    }

    #[test]
    fn fx_voice_scope_seq_routes_slice_punch_to_seq_bus() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.fx_target = FxEditTarget::Voice;
        model.fx_voice_scope = session::VoiceFxScope::Seq;
        model.punch_armed[jambox_core::PUNCH_SLICE as usize] = true;
        let mut out = Outbox::new();
        let track = model.layout.punch_pad_track(jambox_core::PUNCH_SLICE as usize);
        // Slide enough to engage amount (tap alone toggles arm, does not send).
        model.finger_down(1, track.x + 4, track.y + track.h / 2, &mut out);
        model.finger_move(1, track.x + 4, track.y + 8, &mut out);
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    source: 0,
                    slot,
                    ..
                } if *slot == jambox_core::PUNCH_SLICE
            )),
            "SEQ scope must not punch live KEYS bus: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    source: 3,
                    slot,
                    amount,
                    ..
                } if *slot == jambox_core::PUNCH_SLICE && *amount > 0.5
            )),
            "SEQ scope should punch SEQ clip bus: {batch:?}"
        );
    }

    fn midi_ccs(batch: &[Request], cc: u8) -> Vec<u16> {
        batch
            .iter()
            .filter_map(|r| match r {
                Request::MidiEmit {
                    kind,
                    control: Some(c),
                    value: Some(v),
                    ..
                } if kind == "cc" && *c == cc => Some(*v),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn kaoss_midi_gesture_programs() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let top = k.y + 6;
        let bottom = k.y + k.h - 6;
        let left = k.x + 4;
        let right = k.x + k.w - 6;
        let mid_x = k.x + k.w / 2;

        select_kaoss_program(&mut model, "expr");
        model.finger_down(1, mid_x, bottom, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 11).iter().any(|v| *v < 20),
            "low Y ducks expression: {down:?}"
        );
        assert!(
            !down.iter().any(|r| matches!(r, Request::Touch { .. })),
            "EXPR must not start a pad note"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 11).contains(&127),
            "expression springs back to full: {lift:?}"
        );

        select_kaoss_program(&mut model, "bright");
        model.finger_down(1, right, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 74).iter().any(|v| *v > 100),
            "Y opens brightness: {down:?}"
        );
        assert!(
            midi_ccs(&down, 71).iter().any(|v| *v > 100),
            "X raises resonance: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 74).contains(&127) && midi_ccs(&lift, 71).contains(&0),
            "brightness springs back when HOLD FX is off: {lift:?}"
        );

        select_kaoss_program(&mut model, "press");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    value: Some(v),
                    ..
                } if kind == "channel_pressure" && *v > 100
            )),
            "Y is channel pressure: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            lift.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    value: Some(0),
                    ..
                } if kind == "channel_pressure"
            )),
            "pressure springs to zero: {lift:?}"
        );

        select_kaoss_program(&mut model, "glide");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 65).contains(&127),
            "glide switch turns on: {down:?}"
        );
        assert!(
            midi_ccs(&down, 5).iter().any(|v| *v > 100),
            "Y is glide time: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 65).contains(&0),
            "glide turns off on lift: {lift:?}"
        );

        select_kaoss_program(&mut model, "pan");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 10).contains(&64),
            "center of the pad is center pan: {down:?}"
        );
        model.finger_up(1, &mut out);
        out.take();
        model.finger_down(1, left, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 10).iter().any(|v| *v < 10),
            "left edge pans left: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 10).contains(&64),
            "pan springs back to center when HOLD FX is off: {lift:?}"
        );

        select_kaoss_program(&mut model, "mod");
        model.finger_down(1, mid_x, top, &mut out);
        let down = out.take();
        assert!(
            midi_ccs(&down, 1).iter().any(|v| *v > 100),
            "Y is the mod wheel: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 1).contains(&0),
            "mod wheel springs back when HOLD FX is off: {lift:?}"
        );
    }

    #[test]
    fn kaoss_hold_fx_keeps_the_pad_and_springs_when_off() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        let top = k.y + 6;
        let right = k.x + k.w - 6;
        let btn = model.layout.kaoss_fx_hold;

        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.kaoss_fx_hold, "HFX button turns HOLD FX on");

        select_kaoss_program(&mut model, "bright");
        model.finger_down(1, right, top, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            midi_ccs(&lift, 74).is_empty() && midi_ccs(&lift, 71).is_empty(),
            "HOLD FX keeps brightness: {lift:?}"
        );

        select_kaoss_program(&mut model, "echo");
        model.finger_down(1, right, top, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. } if param == "delay_mix" && *value > 0.5
            )),
            "echo raises delay mix: {down:?}"
        );
        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            !lift.iter().any(|r| matches!(
                r,
                Request::Fx { param, .. } if param == "delay_mix"
            )),
            "HOLD FX keeps the echo: {lift:?}"
        );
        assert!(
            model.fx_voice[1] > 0.5,
            "HOLD FX leaves delay mix latched after lift"
        );

        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        assert!(!model.kaoss_fx_hold, "HFX button turns HOLD FX off");
        // SPIKE 1 — soft FX Release ramps wet; drain the tail before asserting dry.
        drain_kaoss_fx_release(&mut model, &mut out);
        assert!(
            model.fx_voice[1] < 0.01,
            "turning HOLD FX off soft-releases the stuck echo"
        );

        model.finger_down(1, right, top, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        out.take();
        assert!(
            model.kaoss_fx_release.is_some() || model.fx_voice[1] > 0.01,
            "lift starts soft FX Release (wet still audible)"
        );
        drain_kaoss_fx_release(&mut model, &mut out);
        assert!(
            model.fx_voice[1] < 0.01,
            "echo soft-releases to dry when HOLD FX is off"
        );
    }

    /// SPIKE 1 — run soft FX Release to completion (or no-op if already done).
    fn drain_kaoss_fx_release(model: &mut NativeModel, out: &mut Outbox) {
        for _ in 0..40 {
            if model.kaoss_fx_release.is_none() {
                break;
            }
            model.tick(0.05, out);
            out.take();
        }
    }

    /// SPIKE 1 — DUB only drives delay_time on Y; touch must still engage delay_mix.
    #[test]
    fn kaoss_dub_touch_engages_wet_delay_and_releases_on_lift() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "dub");
        model.fx_voice = [0.0; 6];
        model.fx_drum = [0.0; 6];
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Mid pad: time/tone mid; wet engage must still bump delay_mix.
        model.finger_down(1, k.x + k.w / 2, k.y + k.h / 2, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "delay_mix" && *value >= kaoss_ui::KAOSS_WET_ENGAGE - 0.001
            )),
            "DUB touch engages delay_mix: {down:?}"
        );
        assert!(
            !down.iter().any(|r| matches!(r, Request::Touch { .. })),
            "DUB is FX-class — no pad note"
        );
        assert!(model.fx_voice[1] >= kaoss_ui::KAOSS_WET_ENGAGE - 0.001);

        model.finger_up(1, &mut out);
        out.take();
        assert!(
            model.kaoss_fx_release.is_some(),
            "lift starts soft FX Release for engaged wet"
        );
        assert!(
            model.fx_voice[1] > 0.2,
            "soft release keeps wet audible just after lift"
        );
        drain_kaoss_fx_release(&mut model, &mut out);
        assert!(
            model.fx_voice[1] < 0.01,
            "soft release ends dry when HOLD FX is off"
        );
        assert!(model.kaoss_fx_release.is_none());
    }

    /// SPIKE 1 — HOLD FX freezes wet; no soft-release ramp on lift.
    #[test]
    fn kaoss_dub_hold_fx_latches_engaged_wet() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "dub");
        model.kaoss_fx_hold = true;
        model.fx_voice = [0.0; 6];
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + k.h / 2, &mut out);
        out.take();
        let wet = model.fx_voice[1];
        assert!(wet >= kaoss_ui::KAOSS_WET_ENGAGE - 0.001);
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.kaoss_fx_release.is_none(), "HOLD FX skips soft release");
        assert!(
            (model.fx_voice[1] - wet).abs() < 0.001,
            "HOLD FX latches engaged delay_mix"
        );
    }

    fn select_kaoss_program(model: &mut NativeModel, id: &str) {
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| panic!("missing kaoss program {id}"));
    }

    fn assert_voice_fx(batch: &[Request], index: u16, param: &str) {
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Voice { index: i },
                    param: p,
                    ..
                } if *i == index && p == param
            )),
            "expected voice {index} {param}, got {batch:?}"
        );
    }

    fn assert_no_bus_fx(batch: &[Request]) {
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Bus,
                    ..
                }
            )),
            "Kaoss pad FX must not wet the master bus: {batch:?}"
        );
    }

    fn assert_drum_group_fx(batch: &[Request], param: &str) {
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::DrumGroup,
                    param: p,
                    ..
                } if p == param
            )),
            "expected drum group {param}, got {batch:?}"
        );
    }

    fn assert_no_voice_fx(batch: &[Request]) {
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Voice { .. },
                    ..
                }
            )),
            "expected no voice FX: {batch:?}"
        );
    }

    fn assert_no_drum_group_fx(batch: &[Request]) {
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::DrumGroup,
                    ..
                }
            )),
            "expected no drum-group FX: {batch:?}"
        );
    }

    #[test]
    fn kaoss_echo_sends_voice_delay_not_bus() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "echo");
        model.morph_a = 2;
        model.morph_b = 5;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Top-right: high delay time (X) and high delay mix (Y).
        model.finger_down(1, k.x + k.w - 8, k.y + 4, &mut out);
        let batch = out.take();
        assert_voice_fx(&batch, 2, "delay_mix");
        assert_voice_fx(&batch, 5, "delay_mix");
        assert_voice_fx(&batch, 2, "delay_time");
        assert_no_bus_fx(&batch);
        assert_no_drum_group_fx(&batch);
        assert!(model.fx_voice[1] > 0.5, "Y should raise voice delay mix");
    }

    #[test]
    fn kaoss_echo_delay_time_snaps_to_bpm_grid() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "echo");
        model.bpm = 120.0;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Left third of pad X → 1/4 band at 120 BPM → 0.5 s delay.
        let x = k.x + k.w / 8;
        let y = k.y + k.h / 2;
        model.finger_down(1, x, y, &mut out);
        let batch = out.take();
        let want = jambox_core::tempo_fx_delay_unit(0.0, 120.0);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "delay_time" && (*value - want).abs() < 1e-4
            )),
            "ECHO X should snap delay_time to 1/4 @ 120: want {want}, got {batch:?}"
        );
        assert!(
            model.status_line.contains("1/4") && model.status_line.contains("120"),
            "status should show division + BPM, got {}",
            model.status_line
        );
        // Drag within the same band → same snapped unit.
        model.finger_move(1, k.x + k.w / 5, y, &mut out);
        let moved = out.take();
        assert!(
            moved.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "delay_time" && (*value - want).abs() < 1e-4
            )) || moved.iter().all(|r| !matches!(
                r,
                Request::Fx { param, .. } if param == "delay_time"
            )),
            "same band should keep 1/4 snap: {moved:?}"
        );
    }

    #[test]
    fn kaoss_wah_rate_snaps_to_bpm_grid() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "wah");
        model.bpm = 120.0;
        let mut out = Outbox::new();
        // Bottom band → 1/4 → 2 Hz → tone_lfo unit via tempo_fx.
        let cell = model.layout.kaoss_cell(4, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        let want = jambox_core::tempo_fx_tone_lfo_unit(0.0, 120.0);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "tone_lfo_rate" && (*value - want).abs() < 1e-3
            )),
            "WAH Y should snap tone_lfo_rate to 1/4 @ 120: want {want}, got {batch:?}"
        );
        assert!(
            model.status_line.contains("1/4") && model.status_line.contains("120"),
            "status should show WAH division, got {}",
            model.status_line
        );
    }

    #[test]
    fn kaoss_fl_rate_x_snaps_to_bpm_grid() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "flange_rate");
        model.bpm = 120.0;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        // Left → 1/4 flanger rate at 120 BPM.
        model.finger_down(1, k.x + 8, k.y + k.h / 2, &mut out);
        let batch = out.take();
        let want = jambox_core::tempo_fx_flanger_rate_unit(0.0, 120.0);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx { param, value, .. }
                    if param == "flanger_rate" && (*value - want).abs() < 1e-3
            )),
            "FL RATE X should snap flanger_rate to 1/4 @ 120: want {want}, got {batch:?}"
        );
        assert!(
            model.status_line.contains("1/4"),
            "status should show FL RATE division, got {}",
            model.status_line
        );
    }

    #[test]
    fn kaoss_flange_plays_note_and_mix_not_rate() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "flange");
        model.morph_a = 0;
        model.morph_b = 0;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Down,
                    ..
                }
            )),
            "FLANGE should play a note on touch: {batch:?}"
        );
        assert_voice_fx(&batch, 0, "flanger_mix");
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::Fx { param, .. } if param == "flanger_rate"
            )),
            "curated FLANGE must not drive rate: {batch:?}"
        );
        assert_no_bus_fx(&batch);
        assert!(model.fx_voice[3] > 0.5, "Y should raise flange amount");
    }

    #[test]
    fn kaoss_echo_drums_sends_kit_group_not_voice() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "echo");
        model.kaoss_fx_target = session::KaossFxTarget::Drums;
        model.morph_a = 2;
        model.morph_b = 5;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w - 8, k.y + 4, &mut out);
        let batch = out.take();
        assert_drum_group_fx(&batch, "delay_mix");
        assert_drum_group_fx(&batch, "delay_time");
        assert_no_voice_fx(&batch);
        assert_no_bus_fx(&batch);
        assert!(model.fx_drum[1] > 0.5, "Y should raise kit delay mix");
    }

    #[test]
    fn kaoss_echo_both_sends_voice_and_kit_group() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "space");
        model.kaoss_fx_target = session::KaossFxTarget::Both;
        model.morph_a = 1;
        model.morph_b = 1;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert_voice_fx(&batch, 1, "reverb_mix");
        assert_drum_group_fx(&batch, "reverb_mix");
        assert_no_bus_fx(&batch);
        assert!(model.fx_voice[2] > 0.5);
        assert!(model.fx_drum[2] > 0.5);
    }

    #[test]
    fn kaoss_set_fx_dest_selects_drums() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_settings_open = true;
        assert_eq!(model.kaoss_fx_target, session::KaossFxTarget::Voice);
        let mut out = Outbox::new();
        let cell = model
            .layout
            .kaoss_settings_third_row(Layout::KAOSS_SET_FX_Y, 0, 1, 48);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.kaoss_fx_target, session::KaossFxTarget::Drums);
    }

    #[test]
    fn kaoss_space_sends_voice_reverb_not_bus() {
        let mut model = model_on_kaoss();
        select_kaoss_program(&mut model, "space");
        model.morph_a = 1;
        model.morph_b = 1;
        let mut out = Outbox::new();
        let k = model.layout.kaoss;
        model.finger_down(1, k.x + k.w / 2, k.y + 4, &mut out);
        let batch = out.take();
        assert_voice_fx(&batch, 1, "reverb_mix");
        assert_voice_fx(&batch, 1, "delay_mix");
        assert_no_bus_fx(&batch);
        assert!(model.fx_voice[2] > 0.5, "Y should raise voice reverb mix");
    }

    #[test]
    fn power_menu_buttons_do_not_open_the_page_underneath() {
        let mut model = NativeModel::new();
        assert_eq!(model.mode, UiMode::Home);
        let mut out = Outbox::new();
        let power = model.layout.nav_power();
        model.finger_down(1, power.x + 8, power.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.power_menu_open, "POWER should open the menu");

        let shut = model.layout.power_shutdown;
        model.finger_down(2, shut.x + shut.w / 2, shut.y + shut.h / 2, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.mode,
            UiMode::Home,
            "shut down must not open a home tile"
        );
        assert!(
            model.power_menu_open,
            "the power menu stays up while shut down runs"
        );
        assert!(
            model.status_line.to_ascii_lowercase().contains("power"),
            "shut down should run the power action, got {}",
            model.status_line
        );

        let screen = model.layout.power_screen_off;
        model.finger_down(3, screen.x + screen.w / 2, screen.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.mode, UiMode::Home);
        assert!(model.screensaver_active(), "screen off should blank");
        assert!(!model.power_menu_open);
    }

    #[test]
    fn midi_wakes_blank_screen_without_swallowing_notes() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        assert!(model.screensaver.activate());
        assert!(model.screensaver_active());

        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(60),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            !model.screensaver_active(),
            "note should wake the blanked panel"
        );
        assert!(
            model.last_midi_activity.contains("n60"),
            "note should still reach the engine/UI path"
        );
    }

    #[test]
    fn panic_sends_midi_all_notes_off_on_every_channel() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.panic_ui_state(&mut out);
        let batch = out.take();
        for channel in 0..16u8 {
            for cc in [120u8, 123, 64] {
                assert!(
                    batch.iter().any(|r| matches!(
                        r,
                        Request::MidiEmit {
                            kind,
                            channel: ch,
                            control: Some(c),
                            value: Some(0),
                            ..
                        } if kind == "cc" && *ch == channel && *c == cc
                    )),
                    "channel {channel} missing CC {cc}: {batch:?}"
                );
            }
        }
    }

    #[test]
    fn kaoss_wipe_fx_clears_midi_gestures() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Usb;
        let mut out = Outbox::new();
        model.wipe_kaoss_fx(&mut out);
        let batch = out.take();
        assert!(
            midi_ccs(&batch, 11).contains(&127),
            "expression back to full: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 74).contains(&127),
            "brightness open: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 71).contains(&0),
            "resonance off: {batch:?}"
        );
        assert!(midi_ccs(&batch, 65).contains(&0), "glide off: {batch:?}");
        assert!(
            midi_ccs(&batch, 5).contains(&0),
            "glide time cleared: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 10).contains(&64),
            "pan centered: {batch:?}"
        );
        assert!(
            midi_ccs(&batch, 1).contains(&0),
            "mod wheel down: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::MidiEmit {
                    kind,
                    value: Some(0),
                    ..
                } if kind == "channel_pressure"
            )),
            "pressure cleared: {batch:?}"
        );
    }

    #[test]
    fn kaoss_wipe_fx_clears_voice_delay_and_reverb() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_settings_open = true;
        model.fx_voice = [0.4, 0.8, 0.6, 0.5, 0.3, 0.2];
        model.fx_drum = [0.2, 0.9, 0.7, 0.1, 0.4, 0.5];
        model.fx_bus = [0.3, 0.7, 0.5, 0.2, 0.6, 0.1];
        let mut out = Outbox::new();
        model.wipe_kaoss_fx(&mut out);
        assert!(model.fx_voice.iter().all(|v| *v == 0.0));
        assert!(model.fx_drum.iter().all(|v| *v == 0.0));
        assert!(model.fx_bus.iter().all(|v| *v == 0.0));
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Voice { .. },
                param,
                value,
            } if param == "delay_mix" && *value == 0.0
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::Voice { .. },
                param,
                value,
            } if param == "reverb_mix" && *value == 0.0
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Fx {
                target: jambox_protocol::FxTargetSpec::DrumGroup,
                param,
                value,
            } if param == "delay_mix" && *value == 0.0
        )));
    }

    #[test]
    fn drum_macro_emits_kit_param() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_edit_open = true;
        model.ensure_library_loaded();
        let mut out = Outbox::new();
        let wave = model.layout.kit_wave;
        model.finger_down(1, wave.x + 4, wave.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.kit_edit_open);
        out.take();
        let track = model.layout.kit_edit_slider(0);
        model.finger_down(2, track.x + 4, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: Some(0),
                ..
            } if param == "drum_tone"
        )));
    }

    #[test]
    fn kit_slider_on_one_drum_does_not_target_the_group() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let track = model.layout.kit_edit_slider(2);
        model.finger_down(2, track.x + 4, track.y + 8, &mut out);
        let batch = out.take();
        let snare_model = jambox_core::drum_model_for_note(45).index() as u8;
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: Some(idx),
                ..
            } if param == "drum_pitch" && *idx == snare_model
        )));
        assert!(!batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, drum: None, .. } if param == "drum_pitch"
        )));
    }

    #[test]
    fn hardware_snare_then_kick_keeps_independent_levels() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let level = model.layout.kit_edit_slider(4);
        model.finger_down(2, level.x + 4, level.y + 8, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        let snare_idx = jambox_core::drum_model_for_note(45).index();
        let kick_idx = jambox_core::DrumModel::Kick.index();
        let snare_level = model.drum_macros[snare_idx][4];
        assert!(snare_level > 0.85, "snare LEVEL high, got {snare_level}");
        assert!((model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3);

        // Hardware snare at full velocity, then soft kick — macros must not
        // cross-contaminate either direction.
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(45),
                velocity: Some(127),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        let _ = out.take();
        assert_eq!(model.kit_selected, 13, "hardware snare should focus B6");
        assert!((model.drum_macros[snare_idx][4] - snare_level).abs() < 1e-6);
        assert!((model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3);

        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(36),
                velocity: Some(20),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        let _ = out.take();
        assert_eq!(model.kit_selected, 4, "hardware kick should focus A5");
        assert!(
            (model.drum_macros[snare_idx][4] - snare_level).abs() < 1e-6,
            "snare LEVEL must survive soft kick focus"
        );
        assert!(
            (model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3,
            "kick LEVEL must not inherit snare's loudness"
        );
        assert!((model.edit_drum_macros()[4] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn kick_level_survives_hardware_snare_hit() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let level = model.layout.kit_edit_slider(4);
        model.finger_down(2, level.x + 4, level.y + 8, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        let kick_idx = jambox_core::DrumModel::Kick.index();
        let snare_idx = jambox_core::drum_model_for_note(45).index();
        let kick_level = model.drum_macros[kick_idx][4];
        assert!(kick_level > 0.85);

        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(45),
                velocity: Some(127),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!((model.drum_macros[kick_idx][4] - kick_level).abs() < 1e-6);
        assert!((model.drum_macros[snare_idx][4] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn snare_level_keeps_after_kick_trigger_and_retargeted_drag() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let snare = model.layout.kit_pad_cell(13);
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.open_kit_edit();
        let level = model.layout.kit_edit_slider(4);
        // Grab near the top of LEVEL while snare is selected.
        model.finger_down(2, level.x + 4, level.y + 8, &mut out);
        let snare_idx = jambox_core::drum_model_for_note(45).index();
        let kick_idx = jambox_core::DrumModel::Kick.index();
        assert!(
            model.drum_macros[snare_idx][4] > 0.85,
            "snare LEVEL should latch high on grab, got {}",
            model.drum_macros[snare_idx][4]
        );
        // Selection flips to kick mid-drag (pad hit / focus change). The held
        // LEVEL finger must keep writing snare, not kick.
        model.kit_selected = 4;
        model.kit_all_drums = false;
        model.finger_move(2, level.x + 4, level.y + level.h / 5, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        assert!(
            model.drum_macros[snare_idx][4] > 0.7,
            "locked snare LEVEL finger must keep writing snare, got {}",
            model.drum_macros[snare_idx][4]
        );
        assert!(
            (model.drum_macros[kick_idx][4] - 0.5).abs() < 1e-3,
            "kick LEVEL must stay at default while snare was being edited, got {}",
            model.drum_macros[kick_idx][4]
        );

        // After the gesture ends, playing kick only changes focus — stored
        // snare LEVEL is untouched.
        model.kit_edit_open = false;
        let kept = model.drum_macros[snare_idx][4];
        model.finger_down(3, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.kit_selected, 4);
        assert!((model.drum_macros[snare_idx][4] - kept).abs() < 1e-6);
        // Shared slider now shows kick's still-default LEVEL (focus change only).
        assert!((model.edit_drum_macros()[4] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn all_drums_slider_writes_the_shared_kit_macros() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let all = model.layout.kit_all;
        model.finger_down(1, all.x + 4, all.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.kit_all_drums);
        out.take();
        model.open_kit_edit();
        let track = model.layout.kit_edit_slider(0);
        model.finger_down(2, track.x + 4, track.y + 8, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth {
                param,
                drum: None,
                ..
            } if param == "drum_tone"
        )));
        let tone = model.drum_macros[0][0];
        assert!(model.drum_macros.iter().all(|m| (m[0] - tone).abs() < 1e-6));
    }

    #[test]
    fn holding_any_pad_starts_a_repeat_lane() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let hat = model.layout.kit_pad_cell(0);
        model.finger_down(1, hat.x + 4, hat.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(1, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.kit_repeat_open);
        out.take();
        let eighth = model.layout.kit_repeat_choice_cell(2);
        model.finger_down(1, eighth.x + 4, eighth.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        model.finger_down(2, hat.x + 4, hat.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Down,
                division: RepeatDivision::Eighth,
                ..
            }
        )));
    }

    #[test]
    fn note_repeat_off_sends_a_single_hit() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOn { note: 36, .. })));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOff { note: 36, .. })));
        assert!(!batch.iter().any(|r| matches!(r, Request::Repeat { .. })));
    }

    #[test]
    fn note_repeat_is_per_drum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        let snare = model.layout.kit_pad_cell(13);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(2, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let quarter = model.layout.kit_repeat_choice_cell(1);
        model.finger_down(2, quarter.x + 4, quarter.y + 4, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        model.finger_down(3, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(3, &mut out);
        out.take();
        model.finger_down(3, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(3, &mut out);
        let none = model.layout.kit_repeat_choice_cell(0);
        model.finger_down(3, none.x + 4, none.y + 4, &mut out);
        model.finger_up(3, &mut out);
        out.take();
        model.finger_down(4, kick.x + 4, kick.y + 4, &mut out);
        model.finger_down(5, snare.x + 4, snare.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                note: 36,
                division: RepeatDivision::Quarter,
                ..
            }
        )));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::NoteOn { note: 45, .. })));
    }

    #[test]
    fn note_repeat_picker_half_then_off() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(2, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let half = model.layout.kit_repeat_choice_cell(5);
        model.finger_down(2, half.x + 4, half.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.drum_repeat[jambox_core::DrumModel::Kick.index()],
            RepeatDivisionChoice::Half
        );
        out.take();
        model.finger_down(3, kick.x + 4, kick.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                note: 36,
                division: RepeatDivision::Half,
                ..
            }
        )));
        assert_eq!(model.note_repeat_button_label(), "NOTE REPEAT: 1/2");
        model.finger_down(4, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(4, &mut out);
        let none = model.layout.kit_repeat_choice_cell(0);
        model.finger_down(4, none.x + 4, none.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(
            model.drum_repeat[jambox_core::DrumModel::Kick.index()],
            RepeatDivisionChoice::Off
        );
        assert_eq!(model.note_repeat_button_label(), "NOTE REPEAT: OFF");
    }

    #[test]
    fn all_drums_note_repeat_writes_every_voice() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        let mut out = Outbox::new();
        let all = model.layout.kit_all;
        model.finger_down(1, all.x + 4, all.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let repeat_btn = model.layout.kit_note_repeat;
        model.finger_down(2, repeat_btn.x + 4, repeat_btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let sixteenth = model.layout.kit_repeat_choice_cell(4);
        model.finger_down(2, sixteenth.x + 4, sixteenth.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model
            .drum_repeat
            .iter()
            .all(|d| *d == RepeatDivisionChoice::Sixteenth));
        assert_eq!(model.note_repeat_button_label(), "NOTE REPEAT: 1/16");
    }

    #[test]
    fn drum_repeat_settings_survive_session_round_trip() {
        let mut model = NativeModel::new();
        let kick = jambox_core::DrumModel::Kick.index();
        model.drum_repeat[kick] = RepeatDivisionChoice::Sixteenth;
        model.drum_repeat[1] = RepeatDivisionChoice::Whole;
        model.drum_repeat_lock = true;
        let json = serde_json::to_string(&model.capture_session()).unwrap();
        let saved: SessionState = serde_json::from_str(&json).unwrap();
        let mut fresh = NativeModel::new();
        let mut out = Outbox::new();
        fresh.apply_session(&saved, &mut out);
        assert_eq!(fresh.drum_repeat, model.drum_repeat);
        assert!(fresh.drum_repeat_lock);
        let expected = model.drum_repeat_slots();
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::DrumRepeat { slots, latch: true } if *slots == expected
        )));
    }

    #[test]
    fn old_session_without_drum_repeat_loads_all_off() {
        let mut v = serde_json::to_value(NativeModel::new().capture_session()).unwrap();
        v.as_object_mut().unwrap().remove("drum_repeat");
        let s: SessionState = serde_json::from_value(v).unwrap();
        assert!(s.drum_repeat.is_empty());
        let mut model = NativeModel::new();
        model.drum_repeat = [RepeatDivisionChoice::Eighth; DRUM_MODEL_COUNT];
        model.apply_session(&s, &mut Outbox::new());
        assert!(model.drum_repeat.iter().all(|d| !d.is_on()));
        // Unknown future slot values degrade to Off instead of panicking.
        assert_eq!(RepeatDivisionChoice::from_slot(200), RepeatDivisionChoice::Off);
        assert_eq!(
            RepeatDivisionChoice::from_slot(5),
            RepeatDivisionChoice::Eighth,
            "legacy TRIPLE slot maps to 1/8"
        );
        for c in RepeatDivisionChoice::ALL {
            assert_eq!(RepeatDivisionChoice::from_slot(c.as_slot()), c);
        }
    }

    #[test]
    fn preset_restores_drum_repeat_and_old_presets_leave_it() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let mut p = PresetSnapshot::default();
        model.drum_repeat = [RepeatDivisionChoice::Quarter; DRUM_MODEL_COUNT];
        model.apply_preset_drum_repeat(&p, &mut out);
        assert!(model.drum_repeat.iter().all(|d| *d == RepeatDivisionChoice::Quarter));
        assert!(out.take().is_empty(), "old preset sends nothing");
        p.drum_repeat = Some(vec![5]);
        p.drum_repeat_lock = Some(true);
        let p: PresetSnapshot =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        model.apply_preset_drum_repeat(&p, &mut out);
        assert_eq!(model.drum_repeat[0], RepeatDivisionChoice::Eighth);
        assert!(model.drum_repeat[1..].iter().all(|d| !d.is_on()));
        assert!(model.drum_repeat_lock);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::DrumRepeat { latch: true, .. })));
    }

    #[test]
    fn seq_playback_clears_latched_note_repeat() {
        let mut model = NativeModel::new();
        let clav = jambox_core::DrumModel::Clave.index();
        model.drum_repeat[clav] = RepeatDivisionChoice::Sixteenth;
        model.drum_repeat_lock = true;
        model.repeat_latched[clav] = true;
        model.repeat_capture_note[clav] = 50;
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 50,
                velocity: 100,
            }],
            1.0,
        );
        model.seq.state = crate::seq::SeqState::Stopped;
        let mut out = Outbox::new();
        let action = model.seq.toggle_play();
        model.apply_seq_action(action, &mut out);
        let reqs = out.take();
        assert!(
            reqs.iter().any(|r| matches!(
                r,
                Request::Repeat {
                    phase: RepeatPhase::Up,
                    note: 50,
                    ..
                }
            )),
            "SEQ play must stop a latched repeat lane, got {reqs:?}"
        );
        assert!(!model.repeat_latched[clav]);
    }

    #[test]
    fn seq_stop_clears_latched_note_repeat() {
        let mut model = NativeModel::new();
        let clav = jambox_core::DrumModel::Clave.index();
        model.drum_repeat[clav] = RepeatDivisionChoice::Sixteenth;
        model.drum_repeat_lock = true;
        model.repeat_latched[clav] = true;
        model.repeat_capture_note[clav] = 50;
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 50,
                velocity: 100,
            }],
            1.0,
        );
        let mut out = Outbox::new();
        let action = model.seq.toggle_play();
        assert!(matches!(action, crate::seq::SeqAction::Stop));
        model.apply_seq_action(action, &mut out);
        let reqs = out.take();
        assert!(
            reqs.iter().any(|r| matches!(
                r,
                Request::Repeat {
                    phase: RepeatPhase::Up,
                    note: 50,
                    ..
                }
            )),
            "SEQ stop must end latched repeat lanes, got {reqs:?}"
        );
        assert!(!model.repeat_latched[clav]);
    }

    #[test]
    fn repeat_lock_survives_pad_release() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        let mut out = Outbox::new();
        let lock = model.layout.kit_repeat_lock;
        model.finger_down(1, lock.x + 4, lock.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.drum_repeat_lock);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::DrumRepeat { latch: true, .. })));
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(2, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Down,
                note: 36,
                ..
            }
        )));
        assert!(!batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                ..
            }
        )));
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
        model.finger_down(3, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                note: 36,
                ..
            }
        )));
        assert!(!model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
    }

    #[test]
    fn hardware_pad_hold_records_repeat_hits() {
        let mut model = NativeModel::new();
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 9,
                note: Some(36),
                velocity: Some(80),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        model.capture_held_repeats_at(origin + Duration::from_millis(260));
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        let ons = model.seq.recorded_on_notes();
        assert!(
            ons.iter().filter(|n| **n == 36).count() >= 3,
            "held MPK kick should keep landing on the 1/8 grid, got {ons:?}"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_off".into(),
                channel: 9,
                note: Some(36),
                velocity: Some(0),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        model.capture_held_repeats_at(origin + Duration::from_millis(800));
        let after = model.seq.recorded_on_notes();
        assert_eq!(
            after.iter().filter(|n| **n == 36).count(),
            ons.iter().filter(|n| **n == 36).count(),
            "release should stop hardware hold-repeat"
        );
    }

    #[test]
    fn note_repeat_interval_matches_musical_division() {
        assert!((RepeatDivisionChoice::Eighth.interval_secs(120.0).unwrap() - 0.25).abs() < 1e-9);
        assert!(
            (RepeatDivisionChoice::Sixteenth
                .interval_secs(120.0)
                .unwrap()
                - 0.125)
                .abs()
                < 1e-9
        );
        assert!((RepeatDivisionChoice::Quarter.interval_secs(120.0).unwrap() - 0.5).abs() < 1e-9);
        assert!(RepeatDivisionChoice::Off.interval_secs(120.0).is_none());
    }

    #[test]
    fn note_repeat_drums_record_into_seq() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        assert_eq!(model.seq.recorded_on_notes(), vec![36]);

        model.capture_held_repeats_at(origin + Duration::from_millis(260));
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        let ons = model.seq.recorded_on_notes();
        assert!(
            ons.iter().filter(|n| **n == 36).count() >= 3,
            "held 1/8 note-repeat should land later hits in the take, got {ons:?}"
        );
        let times = model.seq.recorded_on_times();
        assert!(
            times.windows(2).any(|w| (w[1] - w[0] - 0.25).abs() < 0.05),
            "repeat hits should sit on the 1/8 grid, got {times:?}"
        );

        model.finger_up(1, &mut out);
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload { events, .. } => {
                let kick_ons = events.iter().filter(|e| e.on && e.note == 36).count();
                assert_eq!(
                    kick_ons, 3,
                    "normalize keeps musical 1/8 note-repeat hits on distinct 16ths; sub-16th bursts collapse, got {events:?}"
                );
            }
            _ => panic!("expected seq upload after repeat take"),
        }
    }

    #[test]
    fn note_repeat_off_grid_press_snaps_to_capture_grid() {
        let mut model = NativeModel::new();
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Quarter;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        // Press 200ms into the take — free-timing would stamp 0.2 and warp
        // later 1/4 hits after trim; snap must floor onto the quarter grid.
        model.record_repeat_note_on_at(36, 110, origin + Duration::from_millis(200));
        let times = model.seq.recorded_on_times();
        assert_eq!(times, vec![0.0], "got {times:?}");
        model.hold_repeat_voice(36, origin + Duration::from_millis(200));
        model.capture_held_repeats_at(origin + Duration::from_millis(500));
        model.capture_held_repeats_at(origin + Duration::from_millis(1000));
        model.capture_held_repeats_at(origin + Duration::from_millis(1500));
        let times = model.seq.recorded_on_times();
        assert!(
            times.len() >= 4,
            "expected initial + three 1/4 hits, got {times:?}"
        );
        for (i, t) in times.iter().enumerate() {
            assert!(
                (*t - i as f64 * 0.5).abs() < 1e-6,
                "1/4 hits must stay on the take grid, got {times:?}"
            );
        }
    }

    #[test]
    fn quarter_and_half_note_repeat_backbone_stays_on_bpm() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.bpm = 120.0;
        model.seq.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Quarter;
        model.drum_repeat[jambox_core::DrumModel::Snare.index()] = RepeatDivisionChoice::Half;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        // Off-grid first presses (the live repro shape).
        model.record_repeat_note_on_at(36, 110, origin + Duration::from_millis(180));
        model.hold_repeat_voice(36, origin + Duration::from_millis(180));
        model.record_repeat_note_on_at(38, 110, origin + Duration::from_millis(220));
        model.hold_repeat_voice(38, origin + Duration::from_millis(220));
        for ms in [500u64, 1000, 1500, 2000] {
            model.capture_held_repeats_at(origin + Duration::from_millis(ms));
        }
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload {
                events,
                length_ticks,
                ..
            } => {
                // One bar at 120 BPM = 4 beats * PPQ.
                assert_eq!(
                    length_ticks % (crate::phrases::PPQ * 4),
                    0,
                    "backbone length must be whole bars at SEQ bpm, ticks={length_ticks}"
                );
                assert!(
                    length_ticks >= crate::phrases::PPQ * 4,
                    "expected at least one bar, ticks={length_ticks}"
                );
                let kick_ticks: Vec<u32> = events
                    .iter()
                    .filter(|e| e.on && e.note == 36)
                    .map(|e| e.tick)
                    .collect();
                let snare_ticks: Vec<u32> = events
                    .iter()
                    .filter(|e| e.on && e.note == 38)
                    .map(|e| e.tick)
                    .collect();
                assert!(
                    kick_ticks.len() >= 2,
                    "1/4 kick should survive collapse, got {kick_ticks:?} events={events:?}"
                );
                assert!(
                    snare_ticks.len() >= 1,
                    "1/2 snare should survive collapse, got {snare_ticks:?}"
                );
                let quarter = crate::phrases::PPQ;
                for w in kick_ticks.windows(2) {
                    assert_eq!(
                        w[1] - w[0],
                        quarter,
                        "kick 1/4 spacing broken: {kick_ticks:?}"
                    );
                }
                if snare_ticks.len() >= 2 {
                    let half = crate::phrases::PPQ * 2;
                    for w in snare_ticks.windows(2) {
                        assert_eq!(
                            w[1] - w[0],
                            half,
                            "snare 1/2 spacing broken: {snare_ticks:?}"
                        );
                    }
                }
            }
            other => panic!("expected upload after 1/4+1/2 take, got {other:?}"),
        }
    }

    #[test]
    fn one_shot_drum_does_not_invent_repeat_hits_while_held() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.seq.bpm = 120.0;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let origin = model.seq.rec_origin().expect("take clock");
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        assert_eq!(model.seq.recorded_on_notes(), vec![36]);
    }

    #[test]
    fn note_repeat_drums_record_into_pad_rec() {
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        model.bpm = 120.0;
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        let rec = model.layout.pads_rec;
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.pads_recording.is_some());
        let origin = model.pad_rec_started.expect("pad rec clock");
        model.set_mode(UiMode::Drums);
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(2, kick.x + 4, kick.y + 4, &mut out);
        model.capture_held_repeats_at(origin + Duration::from_millis(260));
        model.capture_held_repeats_at(origin + Duration::from_millis(510));
        model.finger_up(2, &mut out);
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.finger_down(3, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(3, &mut out);
        let ons: Vec<u8> = model.phrases[0]
            .events
            .iter()
            .filter(|e| e.on)
            .map(|e| e.note)
            .collect();
        assert!(
            ons.iter().filter(|n| **n == 36).count() >= 3,
            "pad clip should capture note-repeat kicks, got {ons:?}"
        );
    }

    #[test]
    fn kit_scope_renders_a_one_shot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.open_kit_edit();
        let mut out = Outbox::new();
        model.tick(1.0 / 60.0, &mut out);
        assert!(
            model.kit_wave.iter().any(|s| s.abs() > 0.01),
            "selected drum waveform should be non-silent"
        );
    }

    #[test]
    fn main_kit_view_does_not_rebuild_the_waveform_on_a_pad_tap() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_wave = [0.0; 160];
        model.kit_wave_dirty = false;
        let mut out = Outbox::new();
        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(1, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(1, &mut out);
        model.tick(1.0 / 60.0, &mut out);
        assert!(
            model.kit_wave.iter().all(|s| *s == 0.0),
            "pad trigger must not rebuild the kit waveform"
        );
    }

    #[test]
    fn settings_update_does_not_block_the_ui() {
        host::set_dry_run(true);
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_update;
        let start = Instant::now();
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(200),
            "UPDATE tap blocked for {:?}",
            start.elapsed()
        );
        assert!(model.update_panel_open);
        assert_eq!(model.host_busy(), None);
        assert!(!model.update_busy);
        let home = model.layout.nav_home();
        model.finger_down(2, home.x + 4, home.y + 4, &mut out);
        assert_eq!(model.mode, UiMode::Home);
        host::set_dry_run(false);
    }

    #[test]
    fn on_screen_keys_follow_midi_hotplug_port_snapshots() {
        let mut model = NativeModel::new();
        assert!(model.layout.show_on_screen_keys);

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into()],
            ..MidiPortsReply::default()
        });
        assert!(model.layout.show_on_screen_keys);

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec![
                "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
                "MPK mini 3".into(),
            ],
            ..MidiPortsReply::default()
        });
        assert!(
            !model.layout.show_on_screen_keys,
            "MPK listed on the bus should hide keys off the MAP screen"
        );

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec![
                "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
                "MPK mini 3".into(),
            ],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert!(!model.layout.show_on_screen_keys);

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into()],
            input_connected: String::new(),
            ..MidiPortsReply::default()
        });
        assert!(
            model.layout.show_on_screen_keys,
            "unplug should restore the piano strip"
        );

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec![
                "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
                "MPK mini 3".into(),
            ],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert!(!model.layout.show_on_screen_keys);
    }

    #[test]
    fn synth_keys_hide_when_mpk_is_connected() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        assert!(!model.hardware_keybed_connected());
        let mut out = Outbox::new();
        let key = model.layout.synth_keyboard_white_rect(0);
        model.finger_down(1, key.x + 4, key.y + key.h - 8, &mut out);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::NoteOn { .. })));
        model.finger_up(1, &mut out);
        out.take();

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["MPK mini 3".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert!(model.hardware_keybed_connected());
        assert!(
            !model.layout.show_on_screen_keys,
            "piano strip should yield to sliders/scope"
        );
        assert!(
            model.layout.synth_play_h() > model.layout.synth_sliders.h,
            "SYNTH sliders/scope should grow into the former keybed"
        );
        let grown = model.layout.synth_slider(Layout::SYNTH_SLIDER_COUNT - 1);
        assert!(
            model
                .layout
                .synth_keys
                .contains(grown.x + 4, grown.y + grown.h / 2),
            "former key area should become slider travel"
        );
        model.finger_down(2, key.x + 4, key.y + key.h - 8, &mut out);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::NoteOn { .. })),
            "on-screen keys must stay silent while a keybed is connected"
        );

        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
            ..MidiPortsReply::default()
        });
        assert!(!model.hardware_keybed_connected());
        assert!(model.layout.show_on_screen_keys);
        model.finger_down(3, key.x + 4, key.y + key.h - 8, &mut out);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::NoteOn { .. })),
            "keys should return when only a DIN interface is connected"
        );
    }

    #[test]
    fn connected_mpk_selects_the_mpk_controller_profile() {
        let mut model = NativeModel::new();
        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["MPK mini 3".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "MPK mini 3".into(),
            ..MidiPortsReply::default()
        });
        assert_eq!(model.controller_profile.id, "mpk-mini");
        assert_eq!(model.controller_profile.knob_ccs[0], 70);
    }

    #[test]
    fn synth_keys_hide_when_smk_37_elite_is_connected() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        model.apply_midi_ports(&MidiPortsReply {
            inputs: vec!["SMK-37 Elite-Master:SMK-37 Elite-Master MIDI 1 20:0".into()],
            outputs: vec!["U2MIDI PRO".into()],
            input_connected: "SMK-37 Elite-Master:SMK-37 Elite-Master MIDI 1 20:0".into(),
            ..MidiPortsReply::default()
        });
        assert!(model.hardware_keybed_connected());
        assert!(
            !model.layout.show_on_screen_keys,
            "SMK-37 Elite already has piano keys"
        );
        assert_eq!(model.controller_profile.id, "smk-37-elite");
        assert_eq!(model.controller_profile.knob_ccs[0], 48);
        assert_eq!(model.layout.pad_notes[0], 36);
        assert_eq!(model.controller_profile.punch_index_for_pad(36), Some(0));
        assert!(
            !model.full_vel,
            "Elite velocity is usable; FULL VEL defaults off"
        );
    }

    #[test]
    fn synth_octave_shifts_keyboard_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let key = model.layout.synth_keyboard_white_rect(0); // C relative to C4
        model.finger_down(1, key.x + 4, key.y + key.h - 8, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::NoteOn {
                channel: 0,
                note: 60,
                velocity: 110
            }
        )));
        model.finger_up(1, &mut out);
        out.take();

        model.nudge_synth_octave(1);
        assert_eq!(model.synth_octave, 1);
        model.finger_down(2, key.x + 4, key.y + key.h - 8, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::NoteOn {
                channel: 0,
                note: 72,
                velocity: 110
            }
        )));
    }

    #[test]
    fn synth_lift_smear_does_not_kill_second_key() {
        // Finger A on C, finger B on E; A glides onto E then lifts — E must stay on.
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let c = model.layout.synth_keyboard_white_rect(0);
        let e = model.layout.synth_keyboard_white_rect(2);
        model.finger_down(1, c.x + 4, c.y + c.h - 8, &mut out);
        model.finger_down(2, e.x + 4, e.y + e.h - 8, &mut out);
        out.take();

        model.finger_move(1, e.x + 4, e.y + e.h - 8, &mut out);
        let glide = out.take();
        assert!(
            glide
                .iter()
                .any(|r| matches!(r, Request::NoteOff { note: 60, .. })),
            "leaving C should note-off C: {glide:?}"
        );
        assert!(
            !glide
                .iter()
                .any(|r| matches!(r, Request::NoteOff { note: 64, .. })),
            "glide onto E must not note-off E while finger 2 holds it: {glide:?}"
        );
        assert!(
            !glide
                .iter()
                .any(|r| matches!(r, Request::NoteOn { note: 64, .. })),
            "E is already held — no second note-on: {glide:?}"
        );

        model.finger_up(1, &mut out);
        let lift = out.take();
        assert!(
            !lift
                .iter()
                .any(|r| matches!(r, Request::NoteOff { note: 64, .. })),
            "lifting the smeared finger must not kill E: {lift:?}"
        );

        model.finger_up(2, &mut out);
        let end = out.take();
        assert!(
            end.iter()
                .any(|r| matches!(r, Request::NoteOff { note: 64, .. })),
            "lifting the remaining finger should release E: {end:?}"
        );
    }

    #[test]
    fn chords_c_major_button_plays_local_triad() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        let notes: Vec<u8> = batch
            .iter()
            .filter_map(|r| match r {
                Request::NoteOn {
                    channel: 0, note, ..
                } => Some(*note),
                _ => None,
            })
            .collect();
        assert!(notes.len() >= 3, "expected a triad, got {notes:?}");
        let pcs: Vec<u8> = notes.iter().map(|n| n % 12).collect();
        assert!(pcs.contains(&0) && pcs.contains(&4) && pcs.contains(&7));
        assert_eq!(model.chords_current.unwrap().name(), "C");
    }

    #[test]
    fn chords_hold_keeps_block_notes_through_a_strum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let held: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(
            held.len() >= 3,
            "held chord should be sounding, got {held:?}"
        );

        let play = model.layout.chords_strum_play();
        let mid_y = play.y + play.h / 2;
        model.finger_down(
            2,
            play.x + chords::STRUM_BAND_LEFT_INSET + 2,
            mid_y,
            &mut out,
        );
        model.finger_move(
            2,
            play.x + play.w - chords::STRUM_BAND_RIGHT_INSET - 2,
            mid_y,
            &mut out,
        );
        model.finger_up(2, &mut out);
        let offs: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOff { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(
            offs.iter().all(|n| !held.contains(n)),
            "strum note-off must leave the held chord, offs={offs:?} held={held:?}"
        );
        assert!(!offs.is_empty(), "a strum-only string should still release");
    }

    fn press_g_min7(model: &mut NativeModel, out: &mut Outbox) {
        let g = crate::chords::col_for_root_pc(7);
        let min = model.layout.chords_button(g, 1);
        let seven = model.layout.chords_button(g, 2);
        model.finger_down(1, min.x + 4, min.y + 4, out);
        model.finger_down(2, seven.x + 4, seven.y + 4, out);
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
    }

    #[test]
    fn chords_staggered_combo_lift_keeps_gm7_on_strum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        // Lift min first, then 7 — fingers never come up in the same instant.
        model.finger_up(1, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "first finger up must not collapse m7 to the leftover 7"
        );
        model.finger_up(2, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "strum pad should keep Gm7 after a staggered two-button lift"
        );
        model.tick(0.05, &mut out);
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
        model.tick(0.2, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "grace expiry with nothing held must not rewrite the combo"
        );

        // Opposite order: 7 comes up first, min is "last".
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_hold = false;
        press_g_min7(&mut model, &mut out);
        model.finger_up(2, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "last finger up must not win over the combo"
        );
    }

    #[test]
    fn chords_combo_leftover_repress_does_not_steal_gm7() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        model.finger_up(2, &mut out);
        // Driver re-assigns the last contact as a new id on the leftover 7.
        let g = crate::chords::col_for_root_pc(7);
        let seven = model.layout.chords_button(g, 2);
        model.finger_down(3, seven.x + 4, seven.y + 4, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm7",
            "ghost re-down of the last combo button must not select G7"
        );
        model.finger_up(3, &mut out);
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
    }

    #[test]
    fn chords_combo_subset_commits_after_grace() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        model.finger_up(2, &mut out); // lift 7, keep min
        assert_eq!(model.chords_current.unwrap().name(), "Gm7");
        model.tick(0.25, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "Gm",
            "holding the leftover min after the window should select Gm"
        );
    }

    #[test]
    fn chords_new_root_during_combo_grace_switches_immediately() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        let mut out = Outbox::new();
        press_g_min7(&mut model, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        model.finger_up(2, &mut out);
        let c = crate::chords::col_for_root_pc(0);
        let maj = model.layout.chords_button(c, 0);
        model.finger_down(3, maj.x + 4, maj.y + 4, &mut out);
        assert_eq!(
            model.chords_current.unwrap().name(),
            "C",
            "a different root during the lift window is a new chord"
        );
    }

    #[test]
    fn chords_octave_shifts_block_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        model.chords_octave = 0;
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let base_notes: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(!base_notes.is_empty());
        let oct = model.layout.chords_oct_up();
        model.finger_down(2, oct.x + 4, oct.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let shifted: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert_eq!(model.chords_octave, 1);
        assert!(
            shifted
                .iter()
                .any(|&n| base_notes.iter().any(|&b| n == b + 12)),
            "octave up should re-voice +12; base={base_notes:?} shifted={shifted:?}"
        );
    }

    #[test]
    fn chords_palette_mom_releases_on_lift() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let ons: Vec<_> = out
            .take()
            .into_iter()
            .filter(|r| matches!(r, Request::NoteOn { .. }))
            .collect();
        assert!(ons.len() >= 3, "palette press should sound, got {ons:?}");
        model.finger_up(1, &mut out);
        let offs: Vec<_> = out
            .take()
            .into_iter()
            .filter(|r| matches!(r, Request::NoteOff { .. }))
            .collect();
        assert!(
            offs.len() >= 3,
            "MOM palette lift should silence, got {offs:?}"
        );
        assert!(model.chords_block.iter().all(|n| n.is_none()));
    }

    #[test]
    fn chords_palette_hold_latches_after_lift() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        let after = out.take();
        assert!(
            after.iter().all(|r| !matches!(r, Request::NoteOff { .. })),
            "HOLD should keep notes after lift, got {after:?}"
        );
        assert!(model.chords_block.iter().any(|n| n.is_some()));
    }

    #[test]
    fn chords_hold_survives_switch_to_kaoss() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = true;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.chords_block.iter().any(|n| n.is_some()));

        let kaoss = model.layout.nav_jam(4);
        model.finger_down(2, kaoss.x + 4, kaoss.y + 4, &mut out);
        let switch = out.take();
        assert_eq!(model.mode, UiMode::Kaoss);
        assert!(
            switch.iter().all(|r| !matches!(r, Request::NoteOff { .. })),
            "HOLD chord must keep sounding in KAOSS, got {switch:?}"
        );
        assert!(model.chords_block.iter().any(|n| n.is_some()));
    }

    #[test]
    fn chords_mom_silences_when_leaving() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        model.chords_palette[0] = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let cell = model.layout.chords_palette_slot(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        out.take();
        assert!(model.chords_block.iter().any(|n| n.is_some()));

        let kaoss = model.layout.nav_jam(4);
        model.finger_down(2, kaoss.x + 4, kaoss.y + 4, &mut out);
        let switch = out.take();
        assert_eq!(model.mode, UiMode::Kaoss);
        assert!(
            switch.iter().any(|r| matches!(r, Request::NoteOff { .. })),
            "MOM chord should drop when leaving CHORDS, got {switch:?}"
        );
        assert!(model.chords_block.iter().all(|n| n.is_none()));
    }

    #[test]
    fn kaoss_hold_survives_switch_to_chords() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Local;
        model.kaoss_hold = true;
        model.kaoss_program = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "lead")
            .expect("lead");
        let mut out = Outbox::new();
        let cell = model.layout.kaoss_cell(4, 3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let down = out.take();
        let hold_gesture = down.iter().find_map(|r| match r {
            Request::Touch {
                phase: TouchPhase::Down,
                gesture,
                ..
            } => Some(*gesture),
            _ => None,
        });
        model.finger_up(1, &mut out);
        out.take();
        assert!(model.kaoss_hold_gesture.is_some());

        let chords = model.layout.nav_jam(5);
        model.finger_down(2, chords.x + 4, chords.y + 4, &mut out);
        let switch = out.take();
        assert_eq!(model.mode, UiMode::Chords);
        assert!(
            switch.iter().all(|r| !matches!(
                r,
                Request::Touch {
                    phase: TouchPhase::Up,
                    ..
                }
            )),
            "HOLD drone must keep sounding in CHORDS, got {switch:?}"
        );
        assert_eq!(model.kaoss_hold_gesture, hold_gesture);
    }

    #[test]
    fn chords_record_into_seq_backbone() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_hold = false;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        assert!(model.seq.is_recording());
        let mut out = Outbox::new();
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let ons = model.seq.recorded_on_notes();
        assert!(
            ons.len() >= 3,
            "seq take should capture the triad, got {ons:?}"
        );
        let pcs: Vec<u8> = ons.iter().map(|n| n % 12).collect();
        assert!(pcs.contains(&0) && pcs.contains(&4) && pcs.contains(&7));
        model.finger_up(1, &mut out);
        std::thread::sleep(std::time::Duration::from_millis(20));
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload { events, .. } => {
                assert!(events.iter().any(|e| e.on && e.note % 12 == 0));
            }
            _ => panic!("expected seq upload after chord take"),
        }
    }

    #[test]
    fn chords_record_into_pad_rec() {
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        let rec = model.layout.pads_rec;
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.pads_recording.is_some());
        model.set_mode(UiMode::Chords);
        model.chords_hold = false;
        let c = crate::chords::col_for_root_pc(0);
        let cell = model.layout.chords_button(c, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.finger_down(3, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(3, &mut out);
        let ons: Vec<u8> = model.phrases[0]
            .events
            .iter()
            .filter(|e| e.on)
            .map(|e| e.note)
            .collect();
        assert!(
            ons.len() >= 3,
            "pad clip should capture the triad, got {ons:?}"
        );
        let pcs: Vec<u8> = ons.iter().map(|n| n % 12).collect();
        assert!(pcs.contains(&0) && pcs.contains(&4) && pcs.contains(&7));
    }

    #[test]
    fn chords_strum_sweeps_left_to_right() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_out = OutMode::Local;
        model.chords_current = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let mut out = Outbox::new();
        let play = model.layout.chords_strum_play();
        let mid_y = play.y + play.h / 2;
        model.finger_down(
            1,
            play.x + chords::STRUM_BAND_LEFT_INSET + 2,
            mid_y,
            &mut out,
        );
        let first: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        let strings = model
            .chords_current
            .unwrap()
            .strum_strings_at(chords::strum_base_for_octave(0));
        assert_eq!(
            first,
            vec![strings.first()],
            "left of the plate should sound the lowest string"
        );

        model.finger_move(
            1,
            play.x + play.w - chords::STRUM_BAND_RIGHT_INSET - 2,
            mid_y,
            &mut out,
        );
        let moved: Vec<u8> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::NoteOn { note, .. } => Some(note),
                _ => None,
            })
            .collect();
        assert!(
            moved.contains(&strings.last()),
            "drag right should reach the highest string, got {moved:?}"
        );
    }

    #[test]
    fn chords_key_change_transposes_strum() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_key = 0;
        model.chords_current = Some(ChordSpec::new(0, chords::ChordQuality::Maj));
        let base = chords::strum_base_for_octave(0);
        let before = model.chords_current.unwrap().strum_strings_at(base);
        let mut out = Outbox::new();
        model.set_chords_key(7, &mut out);
        assert_eq!(model.chords_current.unwrap().name(), "G");
        let after = model.chords_current.unwrap().strum_strings_at(base);
        assert_ne!(before, after);
        assert_eq!(
            after.first() % 12,
            7,
            "lowest strum string should move to G"
        );
    }

    #[test]
    fn chords_changes_fill_palette_in_key() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        model.chords_key = 0;
        let pop = crate::chords::PROGRESSIONS
            .iter()
            .position(|p| p.id == "pop")
            .unwrap();
        model.load_changes(pop);
        let names: Vec<String> = model
            .chords_palette
            .iter()
            .flatten()
            .map(|c| c.name())
            .collect();
        assert_eq!(names, ["C", "G", "Am", "F"]);
    }

    #[test]
    fn chords_progs_button_opens_progressions_overlay() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Chords);
        let mut out = Outbox::new();
        let cell = model.layout.chords_tool(3);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.chords_overlay, Some(ChordsOverlay::Changes));
        assert_eq!(model.status_line, "pick progressions");
    }

    #[test]
    fn settings_update_opens_panel_without_blocking_check() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_update;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.update_panel_open, "UPDATE should open the submenu");
        assert!(!model.update_busy, "opening must not start a sync CHECK");
        assert!(model.update_job.is_none());
        assert!(model.update_status.contains("Running:"));
        assert!(model.update_status.contains("CHECK"));
        // CLOSE dismisses
        let close = model.layout.update_close;
        model.finger_down(2, close.x + 4, close.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.update_panel_open);
    }

    #[test]
    fn wifi_and_update_panels_request_usb_power() {
        let mut model = NativeModel::new();
        model.wifi_usb_on = false;
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let wifi = model.layout.settings_wifi;
        model.finger_down(1, wifi.x + 4, wifi.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.wifi_panel_open);
        assert!(model.wifi_usb_wanted());
        assert!(model.wifi_status.contains("Powering"));
        assert!(
            model.wifi_job.is_none(),
            "scan waits until the dongle is up"
        );

        let close = model.layout.wifi_close();
        model.finger_down(2, close.x + 4, close.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.wifi_panel_open);
        assert!(!model.wifi_usb_wanted());

        let upd = model.layout.settings_update;
        model.finger_down(3, upd.x + 4, upd.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.update_panel_open);
        assert!(model.wifi_usb_wanted());
    }

    #[test]
    fn settings_net_latches_wifi_dongle() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let net = model.layout.settings_wifi_usb;
        model.finger_down(1, net.x + 4, net.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.wifi_usb_hold);
        assert!(model.wifi_usb_wanted());
        assert!(model.capture_session().wifi_usb_hold);

        model.finger_down(2, net.x + 4, net.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.wifi_usb_hold);
        assert!(!model.wifi_usb_wanted());
    }

    #[test]
    fn successful_native_ota_schedules_kiosk_reload() {
        let mut model = NativeModel::new();
        let (tx, rx) = std::sync::mpsc::channel();
        model.update_job = Some(rx);
        model.update_job_kind = Some(host::UpdateJobKind::Apply);
        model.update_busy = true;
        tx.send(host::UpdateCheckResult {
            status: "Installed master abc1234\nReloading kiosk…".into(),
            lines: vec!["Installed pidi-native → bin/".into()],
            available: false,
            ok: true,
            reload_kiosk: true,
        })
        .unwrap();
        let mut out = Outbox::new();
        model.tick(0.0, &mut out);
        assert_eq!(model.status_line, "installed");
        assert!(model.reload_ui_in.is_some());
        assert!(!model.take_reexec());
        model.tick(2.0, &mut out);
        assert!(model.take_reexec(), "countdown should request reexec");
        assert!(model.reload_ui_in.is_none());
    }

    #[test]
    fn failed_ota_does_not_reexec() {
        let mut model = NativeModel::new();
        let (tx, rx) = std::sync::mpsc::channel();
        model.update_job = Some(rx);
        model.update_job_kind = Some(host::UpdateJobKind::Apply);
        model.update_busy = true;
        tx.send(host::UpdateCheckResult {
            status: "INSTALL failed (exit 1): network error".into(),
            lines: vec![],
            available: false,
            ok: false,
            reload_kiosk: false,
        })
        .unwrap();
        let mut out = Outbox::new();
        model.tick(0.0, &mut out);
        assert_eq!(model.status_line, "INSTALL failed");
        model.tick(2.0, &mut out);
        assert!(!model.take_reexec());
    }

    #[test]
    fn synth_width_slider_emits_width_command() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(Layout::SYNTH_SLIDER_COUNT - 1);
        model.finger_down(1, track.x + track.w - 6, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "width"
            )),
            "WIDTH should emit synth width, got {batch:?}"
        );
        assert!(model.synth_width > 0.8);
    }

    #[test]
    fn fx_menu_bus_flange_sends_global_flanger_mix() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Bus;
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(3);
        // Right end of the horizontal track → wet ≈ 1.
        model.finger_down(1, track.x + track.w - 8, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Bus,
                    param,
                    ..
                } if param == "flanger_mix"
            )),
            "expected bus flanger_mix, got {batch:?}"
        );
        assert!(model.fx_bus[3] > 0.5);
    }

    #[test]
    fn mix_live_bus_sets_keys_gain() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_LIVE);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "level" && *value > 0.9
            )),
            "expected keys level on MIX LIVE, got {batch:?}"
        );
        assert!(model.synth_params[2] > 0.9);
    }

    #[test]
    fn mix_kit_bus_sets_drum_gain() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_KIT);
        model.finger_down(1, track.x + 8, track.y + track.h - 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "drum_level" && *value < 0.1
            )),
            "expected drum_level on MIX KIT, got {batch:?}"
        );
        assert!(model.drum_level < 0.1);
    }

    #[test]
    fn mix_mic_bus_sets_input_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        assert!((model.input_level - 0.0).abs() < 1e-5);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_MIC);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "input_level" && *value > 0.9
            )),
            "expected MIC level on MIX, got {batch:?}"
        );
        assert!(model.input_level > 0.9);
    }

    #[test]
    fn effects_edit_flanger_sends_secondary_params() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Bus;
        let mut out = Outbox::new();
        let edit = model.layout.effects_edit_btn(3);
        model.finger_down(1, edit.x + 4, edit.y + edit.h / 2, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.effects_edit, Some(3));
        out.take();
        // RATE is param 0 on the flanger edit sheet.
        let track = model.layout.effects_detail_slider(0);
        model.finger_down(2, track.x + track.w - 8, track.y + track.h / 2, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Fx {
                    target: jambox_protocol::FxTargetSpec::Bus,
                    param,
                    ..
                } if param == "flanger_rate"
            )),
            "expected bus flanger_rate from edit sheet, got {batch:?}"
        );
        assert!(model.fx_detail[0].flanger_rate > 0.5);
        let done = model.layout.effects_edit_close();
        model.finger_down(3, done.x + 8, done.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.effects_edit.is_none());
    }

    #[test]
    fn kaoss_punch_link_cycles_and_status_names_the_product_rule() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        let mut out = Outbox::new();
        let btn = model.layout.kaoss_punch_link;
        assert!(btn.w > 0, "PUNCH link footer control must be laid out");
        assert_eq!(
            model.layout.hit(UiMode::Kaoss, btn.x + 4, btn.y + 4),
            Hit::KaossPunchLink
        );
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.kaoss_punch_link, Some(0));
        assert!(
            model.status_line.contains("pad=notes")
                && model.status_line.contains("Punch=rack")
                && model.status_line.contains("RPT"),
            "status should state product rule + slot, got {}",
            model.status_line
        );
        for expected in 1..Layout::PUNCH_PAD_COUNT {
            model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
            model.finger_up(1, &mut out);
            assert_eq!(model.kaoss_punch_link, Some(expected));
        }
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.kaoss_punch_link, None);
        assert!(model.status_line.contains("link OFF"));
    }

    #[test]
    fn kaoss_punch_strip_momentarily_arms_linked_slot_without_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_punch_link = Some(0); // RPT
        let mut out = Outbox::new();
        let strip = model.layout.kaoss_punch_strip();
        let py = strip.y + strip.h / 4; // high amount
        model.finger_down(1, strip.x + 4, py, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::PunchFx { slot: 0, amount, .. } if *amount > 0.5
            )),
            "strip down should punch RPT, got {down:?}"
        );
        assert!(
            down.iter().all(|r| !matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_on"
            )),
            "strip must not play KAOSS notes, got {down:?}"
        );
        assert!(model.punch_armed[0]);
        assert!(model.kaoss_punch_strip_momentary);
        model.finger_up(1, &mut out);
        let up = out.take();
        assert!(
            up.iter()
                .any(|r| matches!(r, Request::PunchFx { slot: 0, amount, .. } if *amount == 0.0)),
            "lift should disarm momentary punch, got {up:?}"
        );
        assert!(!model.punch_armed[0]);
        assert!(!model.kaoss_punch_strip_momentary);
    }

    #[test]
    fn kaoss_main_pad_still_plays_notes_while_punch_linked() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Kaoss);
        model.kaoss_punch_link = Some(2); // LPF
        // LEAD (note program) is default index 0.
        assert!(kaoss_ui::program(model.kaoss_program).note);
        let mut out = Outbox::new();
        let pad = model.layout.kaoss;
        let strip = model.layout.kaoss_punch_strip();
        // Left half of the play surface — outside the strip.
        let px = pad.x + 24;
        let py = pad.y + pad.h / 2;
        assert!(!model.layout.in_kaoss_punch_strip(px, py));
        assert!(strip.x > px);
        model.finger_down(1, px, py, &mut out);
        let down = out.take();
        assert!(
            down.iter().any(|r| matches!(
                r,
                Request::MidiEmit { kind, .. } if kind == "note_on"
            )) || down.iter().any(|r| matches!(r, Request::Touch { .. })),
            "main pad should still play while linked, got {down:?}"
        );
        assert!(
            down.iter().all(|r| !matches!(r, Request::PunchFx { .. })),
            "main pad must not drive Punch, got {down:?}"
        );
        model.finger_up(1, &mut out);
    }

    #[test]
    fn punch_tap_arms_without_changing_stored_amount() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let stored = model.punch_amount[0];
        let mut out = Outbox::new();
        let pad = model.layout.punch_pad_cell(0);
        model.finger_down(1, pad.x + 8, pad.y + 8, &mut out);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "down must not punch until armed"
        );
        model.finger_up(1, &mut out);
        let up = out.take();
        assert!(
            up.iter().any(|r| matches!(
                r,
                Request::PunchFx { slot: 0, amount, .. } if (*amount - stored).abs() < 1e-5
            )),
            "tap should arm at the stored value, got {up:?}"
        );
        assert!(model.punch_armed[0]);
        assert!((model.punch_amount[0] - stored).abs() < 1e-5);
        model.finger_down(2, pad.x + 8, pad.y + 8, &mut out);
        model.finger_up(2, &mut out);
        let off = out.take();
        assert!(
            off.iter()
                .any(|r| matches!(r, Request::PunchFx { slot: 0, amount, .. } if *amount == 0.0)),
            "second tap should disarm, got {off:?}"
        );
        assert!(!model.punch_armed[0]);
        assert!((model.punch_amount[0] - stored).abs() < 1e-5);
    }

    #[test]
    fn punch_slide_sets_amount_while_disarmed() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        let pad = model.layout.punch_pad_cell(1);
        let start_y = pad.y + pad.h / 2;
        model.finger_down(1, pad.x + 8, start_y, &mut out);
        model.finger_move(1, pad.x + 8, pad.y + 6, &mut out);
        let moved = out.take();
        assert!(
            moved.iter().all(|r| !matches!(r, Request::PunchFx { .. })),
            "disarmed slide must not punch, got {moved:?}"
        );
        assert!(!model.punch_armed[1]);
        assert!(
            model.punch_amount[1] > 0.85,
            "slide to the top should raise the stored amount"
        );
    }

    #[test]
    fn punch_rpt_touch_selects_the_division_drawn_under_the_finger() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        for pad in [0usize, 5] {
            for band in 0..jambox_core::PUNCH_GRID_LABELS.len() {
                let (low, high) = jambox_core::punch_grid_band(band);
                let y = model
                    .layout
                    .punch_y_for_amount(pad, 0.5 * (low + high))
                    .round() as i32;
                let x = model.layout.punch_pad_cell(pad).x + 12;
                let mut out = Outbox::new();
                let start_y = model.layout.punch_pad_cell(pad).y + 8;
                model.finger_down(1, x, start_y, &mut out);
                model.finger_move(1, x, y, &mut out);
                model.finger_up(1, &mut out);
                let amount = model.punch_amount[pad];
                assert_eq!(
                    jambox_core::punch_grid_index(amount),
                    band,
                    "pad {pad} touch at band {band} mid gave amount {amount}"
                );
            }
        }
    }

    #[test]
    fn punch_clear_disarms_and_keeps_amounts() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let stored = model.punch_amount[3];
        let mut out = Outbox::new();
        let pad = model.layout.punch_pad_cell(3);
        model.finger_down(1, pad.x + 8, pad.y + 8, &mut out);
        model.finger_up(1, &mut out);
        let _ = out.take();
        assert!(model.punch_armed[3]);
        let clear = model.layout.punch_clear();
        model.finger_down(2, clear.x + 8, clear.y + 8, &mut out);
        model.finger_up(2, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchFx { slot: 3, amount, .. } if *amount == 0.0)),
            "CLEAR should disarm HPF, got {batch:?}"
        );
        assert!(!model.punch_active());
        assert!((model.punch_amount[3] - stored).abs() < 1e-5);
    }

    fn key_notice(kind: &str, note: u8, vel: u16) -> MidiNotice {
        MidiNotice {
            kind: kind.into(),
            channel: 0,
            note: Some(note),
            velocity: Some(vel),
            control: None,
            value: None,
            controller: None,
        }
    }

    #[test]
    fn fingered_chord_on_keybed_selects_chord_in_chords_mode() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Chords, &mut out);
        for n in [57u8, 60, 64, 67] {
            model.on_midi_notice(&key_notice("note_on", n, 100), &mut out);
        }
        assert_eq!(
            model.chords_current,
            Some(ChordSpec::new(9, chords::ChordQuality::Min7))
        );
        for n in [57u8, 60, 64, 67] {
            model.on_midi_notice(&key_notice("note_off", n, 0), &mut out);
        }
        assert!(model.chords_fingered.is_empty());
        // Outside Chords mode the keybed does not change the chord.
        model.switch_mode(UiMode::Synth, &mut out);
        for n in [62u8, 66, 69] {
            model.on_midi_notice(&key_notice("note_on", n, 100), &mut out);
        }
        assert_eq!(
            model.chords_current,
            Some(ChordSpec::new(9, chords::ChordQuality::Min7))
        );
    }

    #[test]
    fn settings_scale_picker_open_select_close_and_sends_scale_lock() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        assert_eq!(model.scale_lock, 0);
        assert!(model.settings_picker.is_none());

        let btn = model.layout.settings_scale;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::Scale));

        let ionian = jambox_core::kaoss_scale_index_by_id("ionian") as usize;
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::Scale));
        let cell = grid.cell_rect(ionian, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.scale_lock, ionian as u8);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::ScaleLock { on: true, root: 0, .. })),
            "got {batch:?}"
        );

        let done = model.layout.settings_picker_done();
        model.finger_down(3, done.x + 4, done.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.settings_picker.is_none());

        // OFF via picker + session round trip.
        model.open_settings_picker(SettingsPicker::Scale);
        model.apply_settings_picker(0, &mut out);
        assert_eq!(model.scale_lock, 0);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::ScaleLock { on: false, .. })));
        model.scale_lock = 3;
        let s = model.capture_session();
        assert_eq!(s.scale_lock, 3);
    }

    #[test]
    fn settings_scale_picker_back_closes() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        model.open_settings_picker(SettingsPicker::Scale);
        assert!(model.can_nav_back());
        model.nav_back(&mut out);
        assert!(model.settings_picker.is_none());
    }

    #[test]
    fn settings_kaoss_y_range_picker_sends_and_persists() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        assert_eq!(model.kaoss_y_bend, 12);
        assert_eq!(model.kaoss_y_vel, (72, 127));

        let bend_btn = model.layout.settings_kaoss_y_bend;
        model.finger_down(1, bend_btn.x + 4, bend_btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::KaossYBend));
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::KaossYBend));
        // index 1 = ±7
        let cell = grid.cell_rect(1, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.kaoss_y_bend, 7);
        model.close_settings_picker();

        let vel_btn = model.layout.settings_kaoss_y_vel;
        model.finger_down(3, vel_btn.x + 4, vel_btn.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::KaossYVel));
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::KaossYVel));
        // index 1 = 1-127
        let cell = grid.cell_rect(1, 0);
        model.finger_down(4, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.kaoss_y_vel, (1, 127));
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::KaossYRange { bend_semis: 7, vel_min: 1, vel_max: 127 }
        )));
        let s = model.capture_session();
        assert_eq!((s.kaoss_y_bend, s.kaoss_y_vel_min, s.kaoss_y_vel_max), (7, 1, 127));
    }

    #[test]
    fn fm_width_slider_sends_fm_width_and_persists() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        assert_eq!(model.fm_width, 0.0);
        let track = model.layout.fm_slider(4);
        model.apply_fm_slider(4, track.y, &mut out); // top = full width
        assert!((model.fm_width - 1.0).abs() < 1e-3);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_width" && (*value - 1.0).abs() < 1e-3
        )));
        // Selected op untouched.
        assert_eq!(model.fm_ops[model.fm_selected].ratio, model.fm_params[0]);
        assert!((model.capture_session().fm_width - 1.0).abs() < 1e-3);
    }

    #[test]
    fn fm_glide_slider_and_mono_toggle_send_synth_and_persist() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let track = model.layout.fm_slider(5);
        model.apply_fm_slider(5, track.y, &mut out);
        assert!((model.fm_glide - 1.0).abs() < 1e-3);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_glide" && (*value - 1.0).abs() < 1e-3
        )));
        model.toggle_fm_mono(&mut out);
        assert!(model.fm_mono);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_mono" && *value >= 0.5
        )));
        let s = model.capture_session();
        assert!(s.fm_mono && (s.fm_glide - 1.0).abs() < 1e-3);
    }

    #[test]
    fn chorus_phaser_sliders_persist_in_session() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.fx_target = FxEditTarget::Voice;
        for (index, param) in [(4, "chorus_mix"), (5, "phaser_mix")] {
            let track = model.layout.settings_fx_slider(index);
            model.apply_fx_slider(index, track.x + track.w - 1, track.y + track.h / 2, false, &mut out);
            assert!(out.take().iter().any(|r| matches!(
                r,
                Request::Fx { param: p, .. } if p == param
            )));
        }
        let s = model.capture_session();
        assert!(s.fx_chorus > 0.99 && s.fx_phaser > 0.99, "insert FX uses horizontal tracks");
    }

    #[test]
    fn horizontal_synth_slider_double_tap_snaps_to_neutral() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let track = model.layout.synth_slider(1);
        let x = track.x + track.w - 4;
        let y = track.y + track.h / 2;
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.synth_params[1] > 0.5);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.synth_params[1] < 0.01,
            "second tap within window must zero the horizontal slider"
        );
    }

    #[test]
    fn full_synth_row_maps_horizontal_tap_to_value() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let mut out = Outbox::new();
        let row = model.layout.synth_slider(2);
        model.finger_down(1, row.x + row.w * 3 / 4, row.y + 2, &mut out);
        assert!(
            model.synth_params[2] > 0.6,
            "tap high in the thick row must snap level"
        );
    }

    #[test]
    fn fx_insert_slider_double_tap_neutral() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Effects);
        model.fx_target = FxEditTarget::Voice;
        model.fx_voice[0] = 0.9;
        let mut out = Outbox::new();
        let row = model.layout.settings_fx_slider(0);
        let x = row.x + row.w - 4;
        let y = row.y + row.h / 2;
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.fx_voice[0] < 0.02,
            "double-tap must zero voice insert, got {}",
            model.fx_voice[0]
        );
    }

    #[test]
    fn env_knob_moves_attack_fader() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Env);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!(model.synth_params[3] > 0.9);
    }

    #[test]
    fn wave_slider_double_tap_restores_default_offset() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Wave);
        model.wave_setup = true;
        model.wave_signals[0].offset = 0.1;
        let mut out = Outbox::new();
        let chrome = crate::wave_viz::chrome(model.layout.content);
        let row = chrome.cols[0].rows[0];
        let x = row.x + 4;
        let y = row.y + row.h / 2;
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            (model.wave_signals[0].offset - 0.5).abs() < 0.02,
            "double-tap restores centred BASE, got {}",
            model.wave_signals[0].offset
        );
    }

    fn punch_midi(
        kind: &str,
        note: Option<u8>,
        velocity: Option<u16>,
        control: Option<u8>,
        value: Option<u16>,
    ) -> MidiNotice {
        MidiNotice {
            kind: kind.into(),
            channel: midi_core::WIRE_PAD_CHANNEL,
            note,
            velocity,
            control,
            value,
            controller: None,
        }
    }

    #[test]
    fn entering_dj_sends_dj_knob_map() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Dj, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "dj")),
            "DJ page hands MPK pads/knobs to the engine's DJ map, got {batch:?}"
        );
    }

    #[test]
    fn dj_hardware_pads_flash_the_grid_and_reach_no_other_handler() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let pad = |note: u8, kind: &str| MidiNotice {
            kind: kind.into(),
            channel: DRUM_CHANNEL,
            note: Some(note),
            velocity: Some(100),
            control: None,
            value: None,
            controller: None,
        };
        model.on_midi_notice(&pad(36, "note_on"), &mut out);
        assert!(model.dj.pad_flash[4] > 0, "pad 1 (note 36) is the bottom-left cell");
        model.on_midi_notice(&pad(43, "note_on"), &mut out);
        assert!(model.dj.pad_flash[3] > 0, "pad 8 (note 43) is the top-right cell");
        model.on_midi_notice(&pad(36, "note_off"), &mut out);
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        let batch = out.take();
        assert!(
            batch.is_empty(),
            "the engine already applied DJ pads/knobs; the UI must not echo, got {batch:?}"
        );
    }

    #[test]
    fn dj_touch_pads_send_press_and_release() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let mut tap_cell = |index: usize| {
            let cell = model.layout.dj_pad_cell(index);
            model.finger_down(1, cell.x + 10, cell.y + 10, &mut out);
            model.finger_up(1, &mut out);
            out.take()
                .into_iter()
                .filter_map(|r| match r {
                    Request::DjPad { deck, button, down } => Some((deck, button, down)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            tap_cell(0),
            vec![(0, "play".to_string(), true), (0, "play".to_string(), false)],
            "top-left cell is deck A PLAY (pad 5)"
        );
        assert_eq!(
            tap_cell(6),
            vec![(1, "sync".to_string(), true), (1, "sync".to_string(), false)],
            "bottom row is deck B"
        );
    }

    #[test]
    fn dj_xfade_slider_uses_the_middle_half_and_shows_the_effective_position() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let track = model.layout.dj_slider(0);
        let y = track.y + track.h / 2;
        let at = |frac: f32| track.x + (frac * track.w as f32).round() as i32;
        model.finger_down(1, at(0.6), y, &mut out);
        out.take();
        for (frac, want) in [(0.5, 0.5), (0.24, 0.0), (0.1, 0.0), (0.77, 1.0), (0.99, 1.0)] {
            model.finger_move(1, at(frac), y, &mut out);
            let sent: Vec<f32> = out
                .take()
                .into_iter()
                .filter_map(|r| match r {
                    Request::DjParam { param, value, .. } if param == "xfade" => Some(value),
                    _ => None,
                })
                .collect();
            assert_eq!(sent, vec![want], "finger at {frac}");
            assert_eq!(
                model.dj.shown_slider(&model.status.dj, 0),
                want,
                "slider draws the effective crossfade"
            );
        }
        model.finger_move(1, at(0.375), y, &mut out);
        let quarter = model.dj.shown_slider(&model.status.dj, 0);
        assert!((quarter - 0.25).abs() < 0.04, "{quarter}");
        model.finger_up(1, &mut out);
    }

    fn dj_seeks(out: &mut Outbox) -> Vec<(u8, f32)> {
        out.take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjSeek { deck, pos } => Some((deck, pos)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn dj_waveform_drag_seeks_once_on_release() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.status.dj.decks[1].loaded = true;
        model.status.dj.decks[1].duration_sec = 200.0;
        let mut out = Outbox::new();
        let wave = model.layout.dj_overview_rect(1);
        let y = wave.y + wave.h / 2;
        model.finger_down(1, wave.x + wave.w / 4, y, &mut out);
        assert_eq!(model.dj.scrub_target(1), Some(0.25));
        model.finger_move(1, wave.x + wave.w / 2, y - 60, &mut out);
        model.finger_move(1, wave.x + wave.w * 3 / 4, y + 80, &mut out);
        assert!(dj_seeks(&mut out).is_empty(), "no seeks while dragging");
        assert_eq!(model.dj.scrub_target(1), Some(0.75), "x tracks even off the row");
        model.finger_up(1, &mut out);
        assert_eq!(dj_seeks(&mut out), vec![(1, 0.75)]);
        assert_eq!(model.dj.scrub_target(1), None);
        assert_eq!(
            model.dj.shown_position(&model.status.dj, 1),
            0.75,
            "playhead holds the target until status catches up"
        );

        // An empty deck's waveform is inert.
        let wave = model.layout.dj_overview_rect(0);
        model.finger_down(2, wave.x + 10, wave.y + 10, &mut out);
        model.finger_up(2, &mut out);
        assert!(dj_seeks(&mut out).is_empty());
    }

    #[test]
    fn dj_double_tap_load_restarts_without_opening_the_picker() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.status.dj.decks[0].loaded = true;
        let mut out = Outbox::new();
        let load = model.layout.dj_load_btn(0);
        let tap = |model: &mut NativeModel, out: &mut Outbox| {
            model.finger_down(1, load.x + 10, load.y + 10, out);
            model.finger_up(1, out);
        };
        tap(&mut model, &mut out);
        assert!(model.dj.picker.is_none(), "first tap waits out the window");
        tap(&mut model, &mut out);
        assert_eq!(dj_seeks(&mut out), vec![(0, 0.0)]);
        model.poll_dj_load(Instant::now() + Duration::from_secs(1));
        assert!(model.dj.picker.is_none(), "a double-tap never leaves the picker open");

        // A lone tap opens the picker once the window passes.
        tap(&mut model, &mut out);
        model.poll_dj_load(Instant::now());
        assert!(model.dj.picker.is_none());
        model.poll_dj_load(Instant::now() + Duration::from_secs(1));
        assert_eq!(model.dj.picker, Some(0));
        assert!(dj_seeks(&mut out).is_empty());
    }

    #[test]
    fn dj_load_on_an_empty_deck_opens_the_picker_at_once() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let load = model.layout.dj_load_btn(1);
        model.finger_down(1, load.x + 10, load.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.dj.picker, Some(1));
    }

    fn picker_model(tracks: usize) -> NativeModel {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.library.entries = (0..tracks)
            .map(|i| pidi_tracks::BrowseEntry {
                kind: pidi_tracks::BrowseKind::Track,
                path: PathBuf::from(format!("/music/t{i}.mp3")),
                name: format!("t{i}.mp3"),
                meta: None,
            })
            .collect();
        model.library.selected = 0;
        model.open_dj_picker_for_test(1);
        model
    }

    fn dj_loads(out: &mut Outbox) -> Vec<(u8, String)> {
        out.take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjLoad { deck, path, .. } => Some((deck, path)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn dj_picker_row_tap_selects_then_loads() {
        let mut model = picker_model(3);
        let mut out = Outbox::new();
        let row = model.layout.dj_browser().row(2);
        let mut tap = |model: &mut NativeModel| {
            model.finger_down(1, row.x + 10, row.y + 10, &mut out);
            model.finger_up(1, &mut out);
            dj_loads(&mut out)
        };
        assert!(tap(&mut model).is_empty(), "first tap only selects");
        assert_eq!(model.library.selected, 2);
        assert_eq!(tap(&mut model), vec![(1, "/music/t2.mp3".to_string())]);
        assert!(model.dj.picker.is_none(), "picker closes after a pick");
    }

    #[test]
    fn dj_picker_owns_the_pads_and_k1_until_it_closes() {
        let mut model = picker_model(20);
        let mut out = Outbox::new();
        model.tick(0.0, &mut out);
        assert!(
            out.take().iter().any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "dj_browse")),
            "open picker hands pads + K1 to the UI"
        );
        let pad = |note: u8| MidiNotice {
            kind: "note_on".into(),
            channel: DRUM_CHANNEL,
            note: Some(note),
            velocity: Some(100),
            control: None,
            value: None,
            controller: None,
        };
        let k1 = |value: u8| MidiNotice {
            kind: "control_change".into(),
            channel: 0,
            note: None,
            velocity: None,
            control: Some(70),
            value: Some(value as u16),
            controller: None,
        };
        let rows = model.layout.dj_browser().rows();
        // Pad 7 (note 42) is DOWN, pad 8 (43) PAGE DOWN, pad 5 (40) PAGE UP.
        model.on_midi_notice(&pad(42), &mut out);
        assert_eq!(model.library.selected, 1);
        model.on_midi_notice(&pad(43), &mut out);
        assert_eq!(model.library.selected, 1 + rows);
        model.on_midi_notice(&pad(40), &mut out);
        assert_eq!(model.library.selected, 1);
        // K1 (absolute on the MPK): the first value anchors, then two CC a row.
        for v in [64, 66, 68, 70] {
            model.on_midi_notice(&k1(v), &mut out);
        }
        assert_eq!(model.library.selected, 4);
        // On-screen pads relabel the same way: cell 4 (pad 1) is LOAD.
        let cell = model.layout.dj_pad_cell(4);
        model.finger_down(1, cell.x + 10, cell.y + 10, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::DjLoad { deck: 1, path, .. } if path == "/music/t4.mp3"
        )));
        assert!(
            !batch.iter().any(|r| matches!(r, Request::DjPad { .. })),
            "browse pads never reach the decks"
        );
        assert!(model.dj.picker.is_none());
        model.tick(0.0, &mut out);
        assert!(
            out.take().iter().any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "dj")),
            "closing restores the deck pads"
        );
        // Deck pads work again.
        model.finger_down(1, cell.x + 10, cell.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert!(out.take().iter().any(|r| matches!(r, Request::DjPad { .. })));
    }

    #[test]
    fn dj_picker_cancel_sort_and_deck_toggle() {
        let mut model = picker_model(5);
        let mut out = Outbox::new();
        let pad = |note: u8| MidiNotice {
            kind: "note_on".into(),
            channel: DRUM_CHANNEL,
            note: Some(note),
            velocity: Some(100),
            control: None,
            value: None,
            controller: None,
        };
        let toggle = model.layout.dj_browser().bar_button();
        model.finger_down(1, toggle.x + 10, toggle.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.dj.picker, Some(0), "top-bar button swaps the target deck");
        model.on_midi_notice(&pad(38), &mut out); // pad 3: SORT
        assert!(model.status_line.starts_with("sort"));
        model.on_midi_notice(&pad(39), &mut out); // pad 4: CANCEL
        assert!(model.dj.picker.is_none());
        assert!(dj_loads(&mut out).is_empty());
    }

    #[test]
    fn browser_up_down_step_and_hold_pages() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Songs);
        model.song_files = (0..40)
            .map(|i| PathBuf::from(format!("/nowhere/song-{i:02}.mid")))
            .collect();
        model.song_selected = 0;
        let mut out = Outbox::new();
        let b = model.layout.song_browser();
        let rows = b.rows();
        let down = b.down();
        let up = b.up();
        model.finger_down(1, up.x + 10, up.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.song_selected, 0, "clamps at the first song");
        for _ in 0..rows {
            model.finger_down(1, down.x + 10, down.y + 10, &mut out);
            model.finger_up(1, &mut out);
        }
        assert_eq!(model.song_selected, rows, "past the last row: next page, first row");
        model.finger_down(1, up.x + 10, up.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.song_selected, rows - 1, "above the first row: previous page, last row");
        // Hold DOWN: one row now, then a page once the delay passes.
        model.finger_down(1, down.x + 10, down.y + 10, &mut out);
        assert_eq!(model.song_selected, rows);
        std::thread::sleep(crate::browser::HoldRepeat::DELAY + Duration::from_millis(20));
        model.tick(0.0, &mut out);
        assert_eq!(model.song_selected, 2 * rows);
        model.finger_up(1, &mut out);
        std::thread::sleep(crate::browser::HoldRepeat::REPEAT + Duration::from_millis(20));
        model.tick(0.0, &mut out);
        assert_eq!(model.song_selected, 2 * rows, "lifting stops the repeat");
        // Tapping a row selects that song.
        let row = b.row(3);
        model.finger_down(1, row.x + 10, row.y + 10, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.song_selected, 2 * rows + 3);
    }

    #[test]
    fn library_k1_steps_the_browser_and_frees_morph() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Library, &mut out);
        assert!(out.take().iter().any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "browse")));
        model.library.entries = (0..30)
            .map(|i| pidi_tracks::BrowseEntry {
                kind: pidi_tracks::BrowseKind::Track,
                path: PathBuf::from(format!("/music/t{i}.mp3")),
                name: format!("t{i}.mp3"),
                meta: None,
            })
            .collect();
        model.library.selected = 0;
        let k1 = |value: u8| MidiNotice {
            kind: "control_change".into(),
            channel: 0,
            note: None,
            velocity: None,
            control: Some(70),
            value: Some(value as u16),
            controller: None,
        };
        let rows = model.layout.library_browser().rows();
        assert!(rows >= 6, "LIBRARY shows {rows} rows");
        model.on_midi_notice(&k1(10), &mut out);
        model.on_midi_notice(&k1(10 + 2 * rows as u8), &mut out);
        assert_eq!(model.library.selected, rows, "K1 past the page edge flips the page");
        model.on_midi_notice(&k1(0), &mut out);
        assert_eq!(model.library.selected, 0, "clamps at the first track");
    }

    #[test]
    fn dj_slider_drag_follows_the_finger_and_double_tap_resets() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        let mut out = Outbox::new();
        let track = model.layout.dj_slider(1); // A LEVEL
        model.finger_down(1, track.x + track.w / 4, track.y + 10, &mut out);
        // Leaving the row vertically keeps the drag.
        model.finger_move(1, track.x + track.w, track.y - 40, &mut out);
        model.finger_up(1, &mut out);
        let values: Vec<f32> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjParam { param, deck: 0, value } if param == "level" => Some(value),
                _ => None,
            })
            .collect();
        assert_eq!(values.len(), 2);
        assert!((values[0] - 0.25).abs() < 0.02 && values[1] > 0.99);
        let tempo = model.layout.dj_slider(3);
        model.finger_down(2, tempo.x + 4, tempo.y + 10, &mut out);
        model.finger_up(2, &mut out);
        model.finger_down(3, tempo.x + 4, tempo.y + 10, &mut out);
        model.finger_up(3, &mut out);
        assert!(out.take().iter().any(
            |r| matches!(r, Request::DjParam { param, value, .. } if param == "tempo" && *value == 0.5)
        ), "double-tap TEMPO returns to the native tempo");
    }

    #[test]
    fn dj_tempo_slider_moves_relative_to_the_synced_value() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Dj);
        model.status.dj.decks[0].loaded = true;
        model.status.dj.decks[0].synced = true;
        model.status.dj.decks[0].tempo_pct = 12.15;
        let mut out = Outbox::new();
        let track = model.layout.dj_slider(3); // A TEMPO
        // Touch far left of the synced thumb: nothing moves.
        model.finger_down(1, track.x + 10, track.y + 10, &mut out);
        assert!(
            !out.take().iter().any(|r| matches!(
                r,
                Request::DjParam { .. } | Request::DjTempoNudge { .. }
            )),
            "touching TEMPO never jumps it"
        );
        let step = track.w / 10;
        model.finger_move(1, track.x + 10 - step, track.y + 10, &mut out);
        model.finger_up(1, &mut out);
        let nudges: Vec<f32> = out
            .take()
            .into_iter()
            .filter_map(|r| match r {
                Request::DjTempoNudge { deck: 0, delta } => Some(delta),
                _ => None,
            })
            .collect();
        assert_eq!(nudges.len(), 1);
        assert!((nudges[0] + 0.1).abs() < 0.01, "{nudges:?}");
        let shown = model.dj.shown_slider(&model.status.dj, 3);
        let pct = (jambox_core::tempo_ratio_unclamped(shown as f64) - 1.0) * 100.0;
        let want = 12.15 + nudges[0] as f64 * 2.0 * jambox_core::DJ_TEMPO_RANGE as f64 * 100.0;
        assert!((pct - want).abs() < 0.05, "eases down from the synced value: {pct} vs {want}");
    }

    #[test]
    fn entering_fx_sends_punch_knob_map() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fx, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "punch")),
            "FX page should steal MPK knobs/pads for punch, got {batch:?}"
        );
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
            "entering FX must re-push pads→FX, got {batch:?}"
        );
    }

    #[test]
    fn fx_punch_ch1_keys_never_arm_even_on_pad_notes() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = true;
        let mut out = Outbox::new();
        for note in [40u8, 36, 60] {
            model.on_midi_notice(
                &MidiNotice {
                    kind: "note_on".into(),
                    channel: 0,
                    note: Some(note),
                    velocity: Some(100),
                    control: None,
                    value: None,
                    controller: None,
                },
                &mut out,
            );
            assert!(
                !model.punch_armed.iter().any(|a| *a),
                "ch1 note {note} must not arm FX pads"
            );
            model.on_midi_notice(
                &MidiNotice {
                    kind: "note_off".into(),
                    channel: 0,
                    note: Some(note),
                    velocity: Some(0),
                    control: None,
                    value: None,
                    controller: None,
                },
                &mut out,
            );
        }
    }

    #[test]
    fn factory_ch10_pad_still_arms_fx_on_lab_mpk_profile() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = true;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 9,
                note: Some(40),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.punch_armed[0],
            "factory ch10 pad hits must arm FX when PAD FX is on"
        );
    }

    #[test]
    fn pad_aftertouch_sets_punch_amount_when_enabled() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_aftertouch = true;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(40), None, None, Some(64)),
            &mut out,
        );
        assert!((model.punch_amount[0] - 64.0 / 127.0).abs() < 1e-5);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "aftertouch on a disarmed pad only stores amount"
        );
    }

    #[test]
    fn pad_aftertouch_only_moves_that_pad() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_aftertouch = true;
        model.punch_armed = [true; Layout::PUNCH_PAD_COUNT];
        model.punch_amount = [0.25; Layout::PUNCH_PAD_COUNT];
        let mut out = Outbox::new();
        // Pad 0 note 40, pad 1 note 41 (MPK Bank A top row).
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(41), None, None, Some(100)),
            &mut out,
        );
        assert!((model.punch_amount[1] - 100.0 / 127.0).abs() < 1e-5);
        assert!(
            (model.punch_amount[0] - 0.25).abs() < 1e-5,
            "other pads must keep their level"
        );
        assert!(
            model.punch_amount[2..]
                .iter()
                .all(|a| (*a - 0.25).abs() < 1e-5)
        );
        // Channel AT follows the last poly pad only — not every armed pad.
        model.on_midi_notice(
            &punch_midi("channel_pressure", None, None, None, Some(10)),
            &mut out,
        );
        assert!((model.punch_amount[1] - 10.0 / 127.0).abs() < 1e-5);
        assert!((model.punch_amount[0] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn drums_mode_aftertouch_never_moves_fx_pad_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_aftertouch = true;
        model.punch_pads_fx = false;
        model.punch_aftertouch_pad = Some(0);
        model.punch_amount[0] = 0.4;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(40), None, None, Some(100)),
            &mut out,
        );
        model.on_midi_notice(
            &punch_midi("channel_pressure", None, None, None, Some(127)),
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - 0.4).abs() < 1e-5,
            "DRUMS mode must ignore aftertouch for FX pad level"
        );
    }

    #[test]
    fn pad_aftertouch_ignored_by_default_on_fx() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        assert!(!model.punch_aftertouch);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("poly_pressure", Some(40), None, None, Some(64)),
            &mut out,
        );
        assert!(
            model.punch_amount[0].abs() < 1e-5,
            "FX aftertouch opt-in is off by default"
        );
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. }))
        );
    }

    #[test]
    fn smk_fader_moves_the_mix_live_slider() {
        let mut model = NativeModel::new();
        model.controller_profile = midi_core::ControllerProfile::smk_37_elite();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(20),
                value: Some(127),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!((model.synth_params[2] - 1.0).abs() < 1e-5);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::Synth { .. })),
            "engine already applied the fader; UI must not double-send"
        );
    }

    #[test]
    fn punch_amounts_start_at_zero() {
        let model = NativeModel::new();
        assert!(
            model.punch_amount.iter().all(|a| *a == 0.0),
            "fresh punch pads must match parked MPK knobs"
        );
    }

    #[test]
    fn punch_grab_hold_commits_and_tap_unlocks() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        let lock = model.layout.punch_lock();
        model.finger_down(1, lock.x + 8, lock.y + 8, &mut out);
        assert!(model.punch_grabbing);
        assert!(!model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchGrab { active: true, .. })),
            "press must start punch_grab"
        );
        model.finger_up(1, &mut out);
        assert!(!model.punch_grabbing);
        assert!(model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchGrab { active: false, .. })),
            "release must commit punch_grab"
        );
        // Tap while locked unlocks.
        model.finger_down(2, lock.x + 8, lock.y + 8, &mut out);
        assert!(!model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchLock { locked: false, .. })),
            "tap GRAB while locked must unlock"
        );
        model.finger_up(2, &mut out);
        assert!(!model.punch_locked);
        assert!(!model.punch_grabbing);
        // Re-grab then CLEAR unlocks.
        model.finger_down(3, lock.x + 8, lock.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.punch_locked);
        out.take();
        let clear = model.layout.punch_clear();
        model.finger_down(4, clear.x + 8, clear.y + 8, &mut out);
        model.finger_up(4, &mut out);
        assert!(!model.punch_locked);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchLock { locked: false, .. })),
            "CLEAR must unlock"
        );
    }

    #[test]
    fn punch_prio_picker_opens_selects_and_sends() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        assert_eq!(
            model.punch_buffer_prio,
            jambox_core::PunchBufferPrio::TapeRptDrop
        );
        let mut out = Outbox::new();
        let prio = model.layout.punch_prio();
        model.fx_settings_open = true;
        model.finger_down(1, prio.x + 8, prio.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::PunchPrio));
        // ALL index 1 = Engage
        let grid = model
            .layout
            .settings_picker_grid(model.settings_picker_count(SettingsPicker::PunchPrio));
        let cell = grid.cell_rect(1, 0);
        model.finger_down(2, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.punch_buffer_prio,
            jambox_core::PunchBufferPrio::Engage
        );
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchBufferPrio { mode: 4 })),
            "PRIO must send punch_buffer_prio"
        );
    }

    #[test]
    fn punch_rpt_grid_source_and_fx_target_cycle() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;

        let rpt = model.layout.punch_rpt_mode();
        model.finger_down(1, rpt.x + 8, rpt.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.settings_picker.is_none());
        assert_eq!(model.punch_rpt_mode, jambox_core::PunchRptMode::Hold);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::PunchRptMode { mode: 1 })));

        let grid = model.layout.punch_grid_mode();
        model.finger_down(2, grid.x + 8, grid.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.punch_grid_mode, jambox_core::PunchGridMode::Smooth);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::PunchGrid { mode: 1 })));

        model.fx_settings_open = false;
        let source = model.layout.punch_source();
        model.finger_down(3, source.x + 8, source.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.punch_source, jambox_core::PunchSource::Drums.as_u8());

        model.set_mode(UiMode::Effects);
        let target = model.layout.settings_fx_target;
        model.finger_down(4, target.x + 8, target.y + 8, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.fx_target, FxEditTarget::Voice);
        model.finger_down(5, target.x + 8, target.y + 8, &mut out);
        model.finger_up(5, &mut out);
        assert_eq!(model.fx_target, FxEditTarget::DrumGroup);
    }

    #[test]
    fn pads_channel_and_arp_pickers_select() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.show_pads_edit_chrome();
        let ch = model.layout.pads_channel;
        model.finger_down(1, ch.x + 4, ch.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::PadsChannel));
        model.apply_settings_picker(5, &mut out); // CH5
        assert_eq!(model.phrases[model.pads_selected.min(15)].out_channel, 4);
        model.close_settings_picker();

        model.set_mode(UiMode::Arp);
        let div = model.layout.arp_tool(2);
        model.finger_down(2, div.x + 4, div.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::ArpDivision));
        model.apply_settings_picker(0, &mut out);
        assert_eq!(model.arp.division, jambox_core::ArpDivision::Quarter);
        model.close_settings_picker();

        let gate = model.layout.arp_tool(6);
        model.finger_down(3, gate.x + 4, gate.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::ArpGate));
        model.apply_settings_picker(0, &mut out);
        assert_eq!(model.arp.gate, 50);
        model.close_settings_picker();

        let arp_out = model.layout.arp_tool(7);
        // Default ARP out is Both → cycle to Local.
        assert_eq!(model.arp.out, OutMode::Both);
        model.finger_down(4, arp_out.x + 4, arp_out.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(model.settings_picker.is_none());
        assert_eq!(model.arp.out, OutMode::Local);
    }

    #[test]
    fn pads_chords_song_out_and_qnt_cycle() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();

        model.set_mode(UiMode::Pads);
        model.hide_pads_edit_chrome();
        let pads_out = model.layout.pads_out;
        assert!(pads_out.w > 0);
        // Default pads out is Both → Local.
        assert_eq!(model.pads_out, OutMode::Both);
        model.finger_down(1, pads_out.x + 4, pads_out.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.settings_picker.is_none());
        assert_eq!(model.pads_out, OutMode::Local);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::EmitMode { target, mode } if target == "clips" && mode == "local"
        )));

        let qnt = model.layout.pads_qnt;
        // Default Bar → Beat → Off.
        assert_eq!(model.clip_quantize, ClipQuantize::Bar);
        model.finger_down(2, qnt.x + 4, qnt.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.clip_quantize, ClipQuantize::Beat);
        model.finger_down(2, qnt.x + 4, qnt.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.clip_quantize, ClipQuantize::Off);

        model.set_mode(UiMode::Chords);
        let chords_out = model.layout.chords_tool(0);
        // Default Both → Local → Usb.
        assert_eq!(model.chords_out, OutMode::Both);
        model.finger_down(3, chords_out.x + 4, chords_out.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.chords_out, OutMode::Local);
        model.finger_down(3, chords_out.x + 4, chords_out.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.chords_out, OutMode::Usb);

        model.set_mode(UiMode::Songs);
        let song_out = model.layout.song_out;
        assert_eq!(model.song_out, OutMode::Both);
        model.finger_down(4, song_out.x + 4, song_out.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.song_out, OutMode::Local);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::EmitMode { target, mode } if target == "clips" && mode == "local"
        )));

        // KAOSS OUT stays an inline 3-way row in settings (≤3 → not SettingsPicker).
        assert_eq!(model.kaoss_out, OutMode::Local);
        assert_eq!(model.kaoss_out.cycle(), OutMode::Usb);
        assert_eq!(model.kaoss_out.cycle().cycle(), OutMode::Both);
        model.kaoss_out = OutMode::Both;
        out.emit_mode("kaoss", model.kaoss_out.wire());
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::EmitMode { target, mode } if target == "kaoss" && mode == "both"
        )));
    }

    #[test]
    fn fx_settings_aftertouch_toggles() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;
        assert!(!model.punch_aftertouch);
        let mut out = Outbox::new();
        let after = model.layout.punch_aftertouch();
        model.finger_down(1, after.x + 8, after.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.punch_aftertouch);
        model.finger_down(1, after.x + 8, after.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.punch_aftertouch);
    }

    #[test]
    fn fx_settings_dry_toggles_and_sends() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;
        assert!(!model.punch_dry);
        let mut out = Outbox::new();
        let dry = model.layout.punch_dry();
        model.finger_down(1, dry.x + 8, dry.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.punch_dry);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchDry { enabled: true })),
            "DRY on must send punch_dry"
        );
        model.finger_down(1, dry.x + 8, dry.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.punch_dry);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchDry { enabled: false })),
            "DRY off must send punch_dry"
        );
        assert!(!model.capture_session().punch_dry);
        model.punch_dry = true;
        assert!(model.capture_session().punch_dry);
    }

    #[test]
    fn mpk_knob_sets_punch_amount_while_disarmed() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("control_change", None, None, Some(70), Some(127)),
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!((model.punch_amount[0] - 1.0).abs() < 1e-5);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "disarmed knob must only store the amount"
        );
    }

    #[test]
    fn smk_relative_knob_nudges_punch_amount() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.controller_profile = midi_core::ControllerProfile::smk_37_elite();
        model.punch_amount[0] = 0.5;
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(48),
                value: Some(1),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - (0.5 + 1.0 / 64.0)).abs() < 1e-5,
            "clockwise tick should nudge, not jump; got {}",
            model.punch_amount[0]
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(48),
                value: Some(127),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - 0.5).abs() < 1e-5,
            "counterclockwise tick should return to last; got {}",
            model.punch_amount[0]
        );
        model.punch_amount[0] = 0.0;
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(48),
                value: Some(127),
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            model.punch_amount[0].abs() < 1e-5,
            "a −1 tick from zero must stay parked, not jump to 1.0; got {}",
            model.punch_amount[0]
        );
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "disarmed encoder must only store the amount"
        );
    }

    #[test]
    fn smk_pad_toggles_punch_arm_on_note_36() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.controller_profile = midi_core::ControllerProfile::smk_37_elite();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: midi_core::WIRE_PAD_CHANNEL,
                note: Some(36),
                velocity: Some(100),
                control: None,
                value: None,
                controller: Some("smk-37-elite".into()),
            },
            &mut out,
        );
        assert!(
            model.punch_armed[0],
            "Elite top-left pad is note 36, not the MPK row-swap"
        );
        assert!(
            !model.punch_armed[4],
            "MPK Bank A bottom-left must stay off"
        );
    }

    #[test]
    fn pads_play_ch10_toggles_phrase_ch1_ignored() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Pads);
        model.phrases[0] = pad_with_one_note();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(model.controller_profile.note_for_phrase_cell(0)),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            !model.phrase_playing[0],
            "ch1 must not launch phrase cell A1"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: midi_core::WIRE_PAD_CHANNEL,
                note: Some(model.controller_profile.note_for_phrase_cell(0)),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(model.phrase_playing[0], "wire ch10 must launch phrase A1");
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::ClipLaunch { slot: 0, .. })),
        );
    }

    #[test]
    fn drums_kit_focus_only_follows_ch10() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.kit_selected = 0;
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(model.controller_profile.note_for_phrase_cell(4)),
                velocity: Some(110),
                control: None,
                value: None,
                controller: None,
            },
            &mut Outbox::new(),
        );
        assert_eq!(model.kit_selected, 0, "ch1 must not move kit selection");
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: DRUM_CHANNEL,
                note: Some(36),
                velocity: Some(110),
                control: None,
                value: None,
                controller: None,
            },
            &mut Outbox::new(),
        );
        assert_ne!(
            model.kit_selected, 0,
            "wire ch10 kick should focus its kit pad"
        );
    }

    #[test]
    fn mpk_pad_toggles_punch_arm() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let stored = model.punch_amount[0];
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        let on = out.take();
        assert!(model.punch_armed[0]);
        assert!(
            on.iter().any(|r| matches!(
                r,
                Request::PunchFx { slot: 0, amount, .. } if (*amount - stored).abs() < 1e-5
            )),
            "Bank A pad 1 should arm RPT, got {on:?}"
        );
        model.on_midi_notice(
            &punch_midi("note_off", Some(40), Some(0), None, None),
            &mut out,
        );
        assert!(out.take().is_empty());
        assert!(model.punch_armed[0]);
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(90), None, None),
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::PunchFx { slot: 0, amount, .. } if *amount == 0.0)));
    }

    #[test]
    fn leaving_fx_resets_pads_to_fx_and_pushes_engine() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = false;
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Synth, &mut out);
        assert!(
            model.punch_pads_fx,
            "pads→kit is FX-only; leaving FX must restore pads→FX"
        );
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
        );
    }

    #[test]
    fn pad_fx_drums_toggle_round_trips_label_and_send_path() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fx, &mut out);
        out.take();
        assert!(model.punch_pads_fx);

        let pads = model.layout.punch_pads();
        model.finger_down(1, pads.x + 8, pads.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            !model.punch_pads_fx,
            "first tap must flip the button to DRUMS"
        );
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: false, .. })),
            "first tap must push pads→kit, got {batch:?}"
        );
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        assert!(
            !model.punch_armed[0],
            "DRUMS mode must not arm punch from pad hits"
        );
        out.take();

        model.finger_down(2, pads.x + 8, pads.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.punch_pads_fx,
            "second tap must restore the PAD FX label"
        );
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "punch")),
            "re-enable must re-assert MODE_PUNCH, got {batch:?}"
        );
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
            "second tap must push pads→FX, got {batch:?}"
        );
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        assert!(
            model.punch_armed[0],
            "after toggle back to PAD FX, pad hits must arm punch again"
        );
    }

    #[test]
    fn reconnect_while_on_fx_restores_punch_knob_map_and_pads_flag() {
        let mut model = NativeModel::new();
        model.connected = false;
        model.set_mode(UiMode::Fx);
        model.punch_pads_fx = true;
        let mut out = Outbox::new();
        model.note_engine_link(true, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "punch")),
            "reconnect on FX must re-enter MODE_PUNCH, got {batch:?}"
        );
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::PunchPads { armed: true, .. })),
            "reconnect must re-push pads→FX, got {batch:?}"
        );
    }

    #[test]
    fn punch_midi_ignores_non_pad_channel() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Fx);
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(40),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(!model.punch_armed[0], "ch1 must not arm punch pad 40");
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 2,
                note: Some(40),
                velocity: Some(100),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!(
            out.take()
                .iter()
                .all(|r| !matches!(r, Request::PunchFx { .. })),
            "non-pad channel must not toggle punch"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "control_change".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!(
            (model.punch_amount[0] - 1.0).abs() < 1e-5,
            "knobs on the keys channel must still set punch depth"
        );
    }

    #[test]
    fn mpk_punch_controls_stay_off_keys_page() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Synth);
        let stored = model.punch_amount[0];
        let mut out = Outbox::new();
        model.on_midi_notice(
            &punch_midi("control_change", None, None, Some(70), Some(127)),
            &mut out,
        );
        model.on_midi_notice(
            &punch_midi("note_on", Some(40), Some(100), None, None),
            &mut out,
        );
        assert!(!model.punch_armed[0]);
        assert!((model.punch_amount[0] - stored).abs() < 1e-5);
        assert!(out
            .take()
            .iter()
            .all(|r| !matches!(r, Request::PunchFx { .. })));
    }

    #[test]
    fn env_sliders_push_global_adsr() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Env);
        let mut out = Outbox::new();
        // Sustain near bottom → low sustain_level.
        let sus = model.layout.env_slider(2);
        model.finger_down(1, sus.x + 8, sus.y + sus.h - 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "sustain_level" && *value < 0.15
            )),
            "expected sustain_level, got {batch:?}"
        );
        assert!(model.env_sustain < 0.15);
        // Decay near top.
        let dec = model.layout.env_slider(1);
        model.finger_down(2, dec.x + 8, dec.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "decay" && *value > 0.85
            )),
            "expected decay, got {batch:?}"
        );
        assert!(model.env_decay > 0.85);
        let saved = model.capture_session();
        assert!((saved.env_decay - model.env_decay).abs() < 1e-5);
        assert!((saved.env_sustain - model.env_sustain).abs() < 1e-5);
        assert!(model.home_tile_order.contains(&UiMode::Env));
    }

    #[test]
    fn mix_live_sends_keys_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_LIVE);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "level" && *value > 0.9
            )),
            "expected LIVE level, got {batch:?}"
        );
        assert!(model.synth_params[2] > 0.9);
    }

    #[test]
    fn mix_kit_sends_drum_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_KIT);
        model.finger_down(1, track.x + 8, track.y + track.h - 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "drum_level" && *value < 0.1
            )),
            "expected KIT drum_level, got {batch:?}"
        );
        assert!(model.drum_level < 0.1);
    }

    #[test]
    fn mix_mic_sends_input_level() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_MIC);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "input_level" && *value > 0.9
            )),
            "expected MIX MIC input_level, got {batch:?}"
        );
        assert!(model.input_level > 0.9);
    }

    #[test]
    fn mix_seq_sends_clip_gain_on_seq_slot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_SEQ);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot, value }
                    if *slot == SEQ_CLIP_SLOT && *value > 1.8
            )),
            "expected SEQ clip_gain, got {batch:?}"
        );
        assert!(model.seq_level > 1.8);
    }

    #[test]
    fn mix_seq_drum_sends_clip_gain_on_drum_slot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_SEQ_DRUM);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot, value }
                    if *slot == SEQ_DRUM_MIX_SLOT && *value > 1.8
            )),
            "expected SEQ DRM clip_gain, got {batch:?}"
        );
        assert!(model.seq_drum_level > 1.8);
    }

    #[test]
    fn mix_seq_kaoss_sends_clip_gain_on_kaoss_slot() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        let mut out = Outbox::new();
        let track = model.layout.mix_bus_slider(Layout::MIX_SEQ_KAOSS);
        model.finger_down(1, track.x + 8, track.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot, value }
                    if *slot == SEQ_KAOSS_MIX_SLOT && *value > 1.8
            )),
            "expected SEQ KSS clip_gain, got {batch:?}"
        );
        assert!(model.seq_kaoss_level > 1.8);
    }

    #[test]
    fn mix_pad_sends_clip_gain_without_reloading() {
        let dir = std::env::temp_dir().join(format!("pidi-mix-pad-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PIDI_PHRASES_DIR", &dir);
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Mix);
        model.phrases[0] = phrases::PhrasePad {
            empty: false,
            length_ticks: 1920,
            events: vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 100,
                ..Default::default()
            }],
            gain: 1.0,
            ..phrases::PhrasePad::default()
        };
        model.phrases[0].empty = false;
        let mut out = Outbox::new();
        let cell = model.layout.mix_pad_cell(0);
        model.finger_down(1, cell.x + 4, cell.y + 4, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot: 0, value } if *value > 1.5
            )),
            "expected pad clip_gain, got {batch:?}"
        );
        assert!(
            batch.iter().all(|r| !matches!(r, Request::ClipLoad { .. })),
            "MIX must not rewrite clip events: {batch:?}"
        );
        assert!(model.phrases[0].gain > 1.5);
        assert_eq!(model.phrases[0].events[0].velocity, 100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pads_vol_sends_clip_gain_not_clip_load() {
        let dir = std::env::temp_dir().join(format!("pidi-mix-vol-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PIDI_PHRASES_DIR", &dir);
        let mut model = NativeModel::new();
        model.pads_edit = true;
        model.pads_selected = 0;
        model.phrases[0] = phrases::PhrasePad {
            empty: false,
            length_ticks: 1920,
            events: vec![WireClipEvent {
                tick: 0,
                on: true,
                channel: 0,
                note: 60,
                velocity: 80,
                ..Default::default()
            }],
            gain: 1.0,
            ..phrases::PhrasePad::default()
        };
        model.phrases[0].empty = false;
        let mut out = Outbox::new();
        model.nudge_pad_gain(phrases::PHRASE_GAIN_STEP, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipGain { slot: 0, value } if (*value - 1.1).abs() < 1e-4
            )),
            "expected clip_gain 1.1, got {batch:?}"
        );
        assert!(
            batch.iter().all(|r| !matches!(r, Request::ClipLoad { .. })),
            "V+/- must not rewrite clip events: {batch:?}"
        );
        assert_eq!(model.phrases[0].events[0].velocity, 80);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_no_longer_hosts_fx_sliders() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let track = model.layout.settings_fx_slider(0);
        model.finger_down(1, track.x + 8, track.y + 8, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().all(|r| !matches!(r, Request::Fx { .. })),
            "Settings must not own FX sliders: {batch:?}"
        );
    }

    #[test]
    fn wifi_settings_opens_panel() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        // Avoid auto-scan thread in the unit test.
        model.wifi_networks.push(crate::wifi::WifiNetwork {
            ssid: "TestNet".into(),
            signal: 70,
            security: "WPA2".into(),
            in_use: false,
        });
        let mut out = Outbox::new();
        let btn = model.layout.settings_wifi;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.wifi_panel_open);
        let row = model.layout.wifi_row(0);
        model.finger_down(2, row.x + 4, row.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model.wifi_kb_open,
            "secured net should open password keyboard"
        );
        assert_eq!(model.wifi_kb_ssid, "TestNet");
    }

    fn wifi_kb_key_rect(model: &NativeModel, want: &str) -> crate::layout::Rect {
        let rows = if model.wifi_kb_sym {
            crate::wifi::keyboard_sym_rows()
        } else {
            crate::wifi::keyboard_abc_rows(model.wifi_kb_shift)
        };
        for (ri, row) in rows.iter().enumerate() {
            let mut col = 0i32;
            for (_label, action, span) in row {
                if *action == want {
                    return model.layout.wifi_kb_key(ri, col, *span);
                }
                col += i32::from(*span);
            }
        }
        panic!("missing keyboard action {want}");
    }

    fn tap_wifi_key(model: &mut NativeModel, out: &mut Outbox, id: i32, action: &str) {
        let key = wifi_kb_key_rect(model, action);
        model.finger_down(id, key.x + 4, key.y + 4, out);
        model.finger_up(id, out);
    }

    #[test]
    fn wifi_keyboard_plus_inserts_and_del_backspaces() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        model.wifi_networks.push(crate::wifi::WifiNetwork {
            ssid: "TestNet".into(),
            signal: 70,
            security: "WPA2".into(),
            in_use: false,
        });
        let mut out = Outbox::new();
        let btn = model.layout.settings_wifi;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let row = model.layout.wifi_row(0);
        model.finger_down(2, row.x + 4, row.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.wifi_kb_open);

        tap_wifi_key(&mut model, &mut out, 3, "a");
        tap_wifi_key(&mut model, &mut out, 4, "b");
        assert_eq!(model.wifi_kb_text, "ab");

        tap_wifi_key(&mut model, &mut out, 5, "back");
        assert_eq!(model.wifi_kb_text, "a", "DEL must delete, not insert '+'");

        tap_wifi_key(&mut model, &mut out, 6, "sym");
        tap_wifi_key(&mut model, &mut out, 7, "+");
        assert_eq!(model.wifi_kb_text, "a+");
        tap_wifi_key(&mut model, &mut out, 8, "back");
        assert_eq!(model.wifi_kb_text, "a");
    }

    #[test]
    fn synth_knobs_move_the_on_screen_sliders() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Synth);
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!((model.synth_params[0] - 1.0).abs() < 0.01);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "morph" && *value > 0.99
        )));
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(1),
                value: Some(100),
                controller: None,
            },
            &mut out,
        );
        assert!(
            (model.synth_params[0] - 1.0).abs() < 0.01,
            "CC1 is the joystick"
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(74),
                value: Some(64),
                controller: None,
            },
            &mut out,
        );
        assert!((model.synth_width - 64.0 / 127.0).abs() < 0.02);
    }

    fn knob_cc(model: &mut NativeModel, out: &mut Outbox, control: u8, value: u8) {
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(control),
                value: Some(value as u16),
                controller: None,
            },
            out,
        );
    }

    /// `(index, unit)` of every `space_param` in a batch.
    fn space_params_sent(batch: &[Request]) -> Vec<(usize, f32)> {
        batch
            .iter()
            .filter_map(|r| match r {
                Request::Synth { param, value, .. } if param == "space_param" => {
                    Some(jambox_core::unpack_space_param(*value))
                }
                _ => None,
            })
            .collect()
    }

    fn sends_synth(batch: &[Request], name: &str) -> Option<f32> {
        batch.iter().rev().find_map(|r| match r {
            Request::Synth { param, value, .. } if param == name => Some(*value),
            _ => None,
        })
    }

    #[test]
    fn space_rows_are_spatial_controls_only() {
        assert_eq!(Layout::SPACE_SLIDER_COUNT, 8);
        assert_eq!(
            jambox_core::SPACE_SLIDER_LABELS,
            ["AZIM", "ELEV", "DIST", "RANGE", "ROOM", "SPREAD", "DOPPLER", "LEVEL"]
        );
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        let batch = out.take();
        assert_eq!(sends_synth(&batch, "space_enable"), Some(1.0));
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::KnobMap { mode, .. } if mode == "space")));
        for timbre in ["morph", "tone", "attack"] {
            assert!(
                sends_synth(&batch, timbre).is_none(),
                "3D SPACE must not send {timbre}"
            );
        }
        let sent = space_params_sent(&batch);
        for index in 0..jambox_core::SPACE_PARAM_COUNT {
            let (_, unit) = sent
                .iter()
                .find(|(i, _)| *i == index)
                .copied()
                .unwrap_or_else(|| panic!("entering 3D SPACE must push param {index}"));
            assert!((unit - model.space.get(index)).abs() < 1e-3);
        }
        assert_eq!(sends_synth(&batch, "level"), Some(model.synth_params[2]));
    }

    #[test]
    fn space_knobs_follow_the_slider_rows() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        out.take();
        for k in 0..Layout::SPACE_SLIDER_COUNT {
            let raw = 20 + 12 * k as u8;
            let want = raw as f32 / 127.0;
            knob_cc(&mut model, &mut out, 70 + k as u8, raw);
            let label = jambox_core::SPACE_SLIDER_LABELS[k];
            assert!(
                (model.space_slider_value(k) - want).abs() < 0.01,
                "K{} must move the {label} row",
                k + 1
            );
            let batch = out.take();
            if k == jambox_core::SPACE_UI_LEVEL {
                let level = sends_synth(&batch, "level").expect("LEVEL sends level");
                assert!((level - want).abs() < 0.01);
                assert!(space_params_sent(&batch).is_empty());
            } else {
                let sent = space_params_sent(&batch);
                assert_eq!(sent.len(), 1, "K{} sends one space_param", k + 1);
                assert_eq!(sent[0].0, k, "K{} must reach engine param {label}", k + 1);
                assert!(
                    (sent[0].1 - want).abs() < 0.01,
                    "{label}: {} vs {want}",
                    sent[0].1
                );
            }
            assert!(
                model.status_line.starts_with(label),
                "{}",
                model.status_line
            );
        }
    }

    #[test]
    fn space_pad_places_the_source_round_the_head() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        out.take();
        let (cx, cy, r) = model.layout.space_pad_circle();
        let cases = [
            (cx + r * 9 / 10, cy, "R 90"),
            (cx - r * 9 / 10, cy, "L 90"),
            (cx, cy - r * 9 / 10, "FRONT"),
            (cx, cy + r * 9 / 10, "BACK"),
        ];
        for (id, (px, py, want)) in cases.into_iter().enumerate() {
            model.finger_down(id as i32 + 1, px, py, &mut out);
            model.finger_up(id as i32 + 1, &mut out);
            assert_eq!(model.space.value_text(jambox_core::SPACE_UI_AZIM), want);
            let sent = space_params_sent(&out.take());
            let azim = model.space.azim;
            assert!(sent
                .iter()
                .any(|(i, u)| *i == jambox_core::SPACE_UI_AZIM && (*u - azim).abs() < 1e-3));
            assert!(sent.iter().any(|(i, _)| *i == jambox_core::SPACE_UI_DIST));
        }
        // The rim is the RANGE edge; the head is the nearest distance.
        model.finger_down(9, cx + r, cy, &mut out);
        model.finger_up(9, &mut out);
        assert!(model.space.dist > 0.99);
        model.finger_down(9, cx + 2, cy, &mut out);
        model.finger_up(9, &mut out);
        assert!(model.space.dist < 0.01);
        assert_eq!(
            model.space.value_text(jambox_core::SPACE_UI_AZIM),
            "R 90",
            "a touch on the head keeps the last direction"
        );
    }

    #[test]
    fn space_double_tap_resets_a_row() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Space, &mut out);
        let row = model.layout.space_slider(jambox_core::SPACE_UI_ROOM);
        let (x, y) = (row.x + row.w - 4, row.y + row.h / 2);
        model.finger_down(1, x, y, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.space.room > 0.95);
        model.finger_down(2, x, y, &mut out);
        model.finger_up(2, &mut out);
        let default = jambox_core::SpaceParams::default().room;
        assert!((model.space.room - default).abs() < 1e-6);
    }

    #[test]
    fn space_layout_rows_and_pad_do_not_overlap() {
        for keys in [true, false] {
            let mut model = NativeModel::new();
            model.layout.show_on_screen_keys = keys;
            let layout = model.layout;
            let pad = layout.space_pad_rect();
            let (cx, cy, r) = layout.space_pad_circle();
            let caption = Layout::SPACE_CAPTION_H;
            assert!(r >= 80, "pad circle radius {r}");
            assert!(cx - r >= pad.x && cx + r <= pad.x + pad.w);
            assert!(cy - r - caption >= pad.y && cy + r + caption <= pad.y + pad.h);
            for oct in [layout.synth_oct_down, layout.synth_oct_up] {
                assert!(pad.intersection(oct).is_none(), "pad under OCT");
            }
            if keys {
                assert!(pad.y + pad.h <= layout.synth_keys.y, "pad over the keys");
            }
            let mut prev_bottom = layout.content.y;
            for index in 0..Layout::SPACE_SLIDER_COUNT {
                let row = layout.space_slider(index);
                assert!(row.h >= 32, "row {index} only {} px tall", row.h);
                assert!(row.y >= prev_bottom, "row {index} overlaps the row above");
                assert!(row.x + row.w < pad.x, "row {index} runs into the pad");
                for oct in [layout.synth_oct_down, layout.synth_oct_up] {
                    assert!(row.intersection(oct).is_none());
                }
                if keys {
                    assert!(
                        row.y + row.h <= layout.synth_keys.y,
                        "row {index} over the keys"
                    );
                }
                assert_eq!(
                    layout.hit(UiMode::Space, row.x + row.w / 2, row.y + row.h / 2),
                    Hit::SpaceSlider(index)
                );
                // Worst-case label + readout at text scale 2 (≤ 14 px per glyph).
                let mut p = jambox_core::SpaceParams::default();
                for unit in [0.0, 0.3, 0.5, 0.77, 1.0] {
                    p.set(index, unit);
                    let chars =
                        jambox_core::SPACE_SLIDER_LABELS[index].len() + p.value_text(index).len();
                    assert!(
                        chars as i32 * 14 + 30 <= row.w,
                        "row {index} text would collide"
                    );
                }
                prev_bottom = row.y + row.h;
            }
            assert_eq!(layout.hit(UiMode::Space, cx, cy), Hit::SpacePad);
        }
    }

    #[test]
    fn fm_knobs_move_the_on_screen_sliders() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(70),
                value: Some(127),
                controller: None,
            },
            &mut out,
        );
        assert!((model.fm_params[0] - 1.0).abs() < 0.01);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_clang" && *value > 0.99
        )));
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(74),
                value: Some(64),
                controller: None,
            },
            &mut out,
        );
        assert!((model.fm_width - 64.0 / 127.0).abs() < 0.02);
        model.fm_patches_open = true;
        let before = model.fm_params[1];
        model.on_midi_notice(
            &MidiNotice {
                kind: "cc".into(),
                channel: 0,
                note: None,
                velocity: None,
                control: Some(71),
                value: Some(10),
                controller: None,
            },
            &mut out,
        );
        assert!((model.fm_params[1] - before).abs() < 0.001);
    }

    #[test]
    fn fm_mode_enables_engine_and_plays_a_key() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let tile = model.layout.home_tile(1, 0);
        model.set_mode(UiMode::Home);
        model.finger_down(1, tile.x + 8, tile.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Fm);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_enable" && *value > 0.5
        )));
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::KnobMap { mode, .. } if mode == "fm"
        )));

        let open = model.layout.fm_patch_button();
        model.finger_down(2, open.x + 4, open.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.fm_patches_open);
        let grid = model.layout.fm_patch_grid(jambox_core::FM_RECIPE_COUNT);
        let rec = grid.cell_rect(1, 0);
        model.finger_down(3, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.fm_recipe, 1);
        assert_eq!(model.fm_patch_name, "E.PIANO");
        let done = model.layout.fm_patch_done();
        model.finger_down(4, done.x + 4, done.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(!model.fm_patches_open);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_recipe" && (*value - 1.0).abs() < 0.1
        )));

        let key = model.layout.synth_keyboard_white_rect(0);
        model.finger_down(3, key.x + 4, key.y + 4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(r, Request::NoteOn { .. })));
        model.finger_up(3, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(r, Request::NoteOff { .. })));
    }

    #[test]
    fn drawing_one_operator_into_another_sends_a_link() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        let packed = jambox_core::pack_fm_link(0, 1, 0.7);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. }
                    if param == "fm_connect" && (*value - packed).abs() < 0.05
            )),
            "{batch:?}"
        );
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
        assert_eq!(model.fm_selected, 0);

        let clear = model.layout.fm_clear();
        model.finger_down(2, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, .. } if param == "fm_clear"
        )));
        assert_eq!(model.fm_matrix[0][1], 0.0);
    }

    #[test]
    fn selecting_e_or_f_and_moving_ratio_targets_ops_4_5_and_moves_preview() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        for op in [4usize, 5] {
            let (cx, cy) = model.layout.fm_op_center(op);
            model.finger_down(1, cx, cy, &mut out);
            model.finger_up(1, &mut out);
            assert_eq!(model.fm_selected, op);
            out.take();

            // Raise OUT so the spare op is a carrier in the WAVE scope.
            model.set_fm_slider_unit(1, 1.0, &mut out);
            let before = {
                let mut cycle = [0.0f32; 256];
                jambox_core::FmSynth::preview_cycle(model.fm_patch(), &mut cycle);
                cycle
            };
            model.set_fm_slider_unit(0, 0.95, &mut out);
            let batch = out.take();
            let mut saw_op = false;
            let mut saw_clang_after_op = false;
            for r in &batch {
                match r {
                    Request::Synth { param, value, .. } if param == "fm_op" => {
                        saw_op = (*value - op as f32).abs() < 0.01;
                    }
                    Request::Synth { param, value, .. }
                        if param == "fm_clang" && saw_op && *value > 0.9 =>
                    {
                        saw_clang_after_op = true;
                    }
                    _ => {}
                }
            }
            assert!(
                saw_op && saw_clang_after_op,
                "op {} ratio must send fm_op then fm_clang, got {batch:?}",
                jambox_core::OP_NAMES[op]
            );
            assert!((model.fm_ops[op].ratio - 0.95).abs() < 0.01);
            let mut after = [0.0f32; 256];
            jambox_core::FmSynth::preview_cycle(model.fm_patch(), &mut after);
            let diff: f32 = before
                .iter()
                .zip(after.iter())
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(
                diff > 1.0,
                "op {} ratio must move WAVE preview, diff={diff}",
                jambox_core::OP_NAMES[op]
            );
        }
    }

    #[test]
    fn drawing_the_same_fm_link_again_erases_it_and_undo_puts_it_back() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(
            model.fm_matrix[0][1], 0.0,
            "drawing an existing link erases it"
        );
        let undo = model.layout.fm_undo();
        model.finger_down(2, undo.x + 4, undo.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
        let save = model.layout.fm_save();
        model.finger_down(3, save.x + 4, save.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.fm_name_open);
        let key = model.layout.fm_name_key(0);
        model.finger_down(4, key.x + 4, key.y + 4, &mut out);
        model.finger_up(4, &mut out);
        let ok = model.layout.fm_name_ok();
        model.finger_down(5, ok.x + 4, ok.y + 4, &mut out);
        model.finger_up(5, &mut out);
        assert!(model.fm_user_live);
        assert_eq!(model.fm_patches.len(), 1);
        assert!(model.fm_patch_name.starts_with('Q') || model.fm_patch_name.contains('Q'));
        let clear = model.layout.fm_clear();
        model.finger_down(6, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(6, &mut out);
        assert_eq!(model.fm_matrix[0][1], 0.0);
        let open = model.layout.fm_patch_button();
        model.finger_down(7, open.x + 4, open.y + 4, &mut out);
        model.finger_up(7, &mut out);
        let grid = model.layout.fm_patch_grid(jambox_core::FM_RECIPE_COUNT + 1);
        let user = grid.cell_rect(jambox_core::FM_RECIPE_COUNT, 0);
        model.finger_down(8, user.x + 4, user.y + 4, &mut out);
        model.finger_up(8, &mut out);
        assert!(model.fm_user_live);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);
    }

    #[test]
    fn tapping_feedback_ring_inside_op_hit_erases_self_loop() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let clear = model.layout.fm_clear();
        model.finger_down(9, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(9, &mut out);

        let (ax, ay) = model.layout.fm_op_center(0);
        // Drag off-center then release still on A → feedback self-loop.
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, ax + 30, ay, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            model.fm_matrix[0][0] > 0.04,
            "expected A feedback, got {}",
            model.fm_matrix[0][0]
        );

        let ring = model.layout.fm_feedback_ring_radius(model.fm_matrix[0][0]);
        // Sit just inside the op hit pad but on the ring halo (the broken case).
        let reach = (Layout::FM_OP_RADIUS + 12) as f32;
        assert!(
            ring <= reach + 2.0,
            "ring {ring} should sit near op hit reach {reach}"
        );
        let tap_x = ax + (ring as i32) - 4;
        let tap_y = ay;
        assert!(
            model.layout.fm_op_hit(tap_x, tap_y) == Some(0),
            "tap must land in FmOp (the steal that blocked erase)"
        );
        assert!(
            model.layout.fm_on_feedback_ring(tap_x, tap_y, 0, model.fm_matrix[0][0]),
            "tap must count as on the feedback ring"
        );
        model.finger_down(2, tap_x, tap_y, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(
            model.fm_matrix[0][0], 0.0,
            "tap on feedback ring must erase the self-loop"
        );
    }

    #[test]
    fn redrawing_feedback_self_loop_still_erases() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let clear = model.layout.fm_clear();
        model.finger_down(9, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(9, &mut out);
        let (ax, ay) = model.layout.fm_op_center(0);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, ax + 30, ay, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.fm_matrix[0][0] > 0.04);
        model.finger_down(2, ax, ay, &mut out);
        model.finger_move(2, ax + 30, ay, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.fm_matrix[0][0], 0.0);
    }

    #[test]
    fn tapping_an_fm_wire_erases_that_connection() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        // Start from an empty graph so recipe wires don't steal the tap.
        let clear = model.layout.fm_clear();
        model.finger_down(9, clear.x + 4, clear.y + 4, &mut out);
        model.finger_up(9, &mut out);
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert!((model.fm_matrix[0][1] - 0.7).abs() < 0.05);

        // Peak of the stroked quadratic sits ~14px off the chord (control at +28).
        let mx = (ax + bx) / 2;
        let my = (ay + by) / 2 + 14;
        assert_eq!(
            model.layout.fm_link_hit(mx, my, &model.fm_matrix),
            Some((0, 1)),
            "test point must land on the A→B wire"
        );
        model.finger_down(2, mx, my, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.fm_matrix[0][1], 0.0, "tap on wire must erase the link");
    }

    #[test]
    fn deleting_a_saved_fm_patch_removes_it_from_the_list() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (ax, ay) = model.layout.fm_op_center(0);
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, ax, ay, &mut out);
        model.finger_move(1, bx, by, &mut out);
        model.finger_up(1, &mut out);

        model.fm_name_open = true;
        model.fm_name_buf = "TESTPATCH".into();
        model.commit_fm_name();
        assert_eq!(model.fm_patches.len(), 1);
        assert!(model.fm_user_live);

        model.open_fm_patches();
        let del = model.layout.fm_patch_delete();
        model.finger_down(2, del.x + 4, del.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.fm_patches.is_empty(), "DEL must remove the saved patch");
        assert!(!model.fm_user_live);
        assert!(model.status_line.contains("deleted"));
    }

    #[test]
    fn del_on_factory_recipe_does_not_remove_anything() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.open_fm_patches();
        let del = model.layout.fm_patch_delete();
        model.finger_down(1, del.x + 4, del.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.fm_patches.is_empty());
        assert!(model.status_line.contains("select a saved patch"));
    }

    #[test]
    fn first_select_of_user_fm_patch_pushes_saved_sustain_not_prior_recipe() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();

        // Carrier/mod sustains no stock recipe uses, so a missed push is obvious.
        const MOD_SUS: f32 = 0.13;
        const CAR_SUS: f32 = 0.29;
        let mut ops = [[0.15_f32, 0.0, 0.0, 0.3, 0.0]; 6];
        ops[0] = [0.52, 0.0, 0.06, 0.10, MOD_SUS];
        ops[3] = [0.12, 1.0, 0.0, 0.50, CAR_SUS];
        let mut matrix = [[0.0; 6]; 6];
        matrix[0][3] = 0.70;
        model.fm_patches.push(session::FmNamedPatch {
            name: "SUSTEST".into(),
            patch: session::FmUserPatch::from_six(ops, matrix),
        });

        // Sit on E.PIANO first so the live engine recipe ≠ the saved sustains.
        let open = model.layout.fm_patch_button();
        model.finger_down(1, open.x + 4, open.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let grid = model.layout.fm_patch_grid(jambox_core::FM_RECIPE_COUNT + 1);
        let epiano = grid.cell_rect(1, 0);
        model.finger_down(2, epiano.x + 4, epiano.y + 4, &mut out);
        model.finger_up(2, &mut out);
        out.take();
        assert_eq!(model.fm_recipe, 1);
        let prior_car = model.fm_ops[3].sustain;
        assert!(
            (prior_car - CAR_SUS).abs() > 0.2,
            "precondition: prior recipe sustain {prior_car} must differ from saved {CAR_SUS}"
        );

        // First select of the user patch — previously kept the prior recipe's sustain.
        let user = grid.cell_rect(jambox_core::FM_RECIPE_COUNT, 0);
        model.finger_down(3, user.x + 4, user.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(model.fm_user_live);
        assert!((model.fm_ops[3].sustain - CAR_SUS).abs() < 0.01);
        assert!((model.fm_ops[0].sustain - MOD_SUS).abs() < 0.01);

        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, .. } if param == "fm_recipe"
            )),
            "user patch must not reset via fm_recipe on first select: {batch:?}"
        );
        let mut sustains = Vec::new();
        let mut cur_op: Option<usize> = None;
        for r in &batch {
            match r {
                Request::Synth { param, value, .. } if param == "fm_op" => {
                    cur_op = Some(value.round() as usize);
                }
                Request::Synth { param, value, .. } if param == "fm_sustain" => {
                    if let Some(op) = cur_op {
                        sustains.push((op, *value));
                    }
                }
                _ => {}
            }
        }
        assert!(
            sustains
                .iter()
                .any(|(op, v)| *op == 3 && (*v - CAR_SUS).abs() < 0.01),
            "expected op D sustain {CAR_SUS}, got {sustains:?}"
        );
        assert!(
            sustains
                .iter()
                .any(|(op, v)| *op == 0 && (*v - MOD_SUS).abs() < 0.01),
            "expected op A sustain {MOD_SUS}, got {sustains:?}"
        );
    }

    #[test]
    fn tapping_an_operator_selects_it() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        let (bx, by) = model.layout.fm_op_center(1);
        model.finger_down(1, bx, by, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.fm_selected, 1);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_op" && (*value - 1.0).abs() < 0.1
        )));
    }

    #[test]
    fn back_from_fm_patches_stays_on_the_drawing_board() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let tile = model.layout.home_tile(1, 0);
        model.finger_down(1, tile.x + 8, tile.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Fm);

        let open = model.layout.fm_patch_button();
        model.finger_down(2, open.x + 4, open.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.fm_patches_open);

        let back = model.layout.nav_back();
        model.finger_down(3, back.x + 4, back.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.mode, UiMode::Fm);
        assert!(!model.fm_patches_open);

        let save = model.layout.fm_save();
        model.finger_down(4, save.x + 4, save.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(model.fm_name_open);
        model.finger_down(5, back.x + 4, back.y + 4, &mut out);
        model.finger_up(5, &mut out);
        assert_eq!(model.mode, UiMode::Fm);
        assert!(!model.fm_name_open);

        model.finger_down(6, back.x + 4, back.y + 4, &mut out);
        model.finger_up(6, &mut out);
        assert_eq!(model.mode, UiMode::Home);
    }

    #[test]
    fn leaving_fm_keeps_fm_voice_until_synth_page() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.switch_mode(UiMode::Kaoss, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::Synth { param, value, .. } if param == "fm_enable" && *value > 0.5
            )),
            "FM melody must stick after leaving the FM page: {batch:?}"
        );
        model.switch_mode(UiMode::Synth, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Synth { param, value, .. } if param == "fm_enable" && *value < 0.5
        )));
    }

    #[test]
    fn seq_fm_take_uploads_fm_clip_voice() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Fm, &mut out);
        out.take();
        model.seq.bpm = 120.0;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let key = model.layout.synth_keyboard_white_rect(0);
        model.finger_down(1, key.x + 4, key.y + 4, &mut out);
        model.finger_up(1, &mut out);
        let action = model.seq.toggle_record();
        model.apply_seq_action(action, &mut out);
        let voice = clip_load_voice_for(&out.take(), SEQ_CLIP_SLOT).expect("seq clip");
        assert!(
            voice.fm,
            "FM backbone must bake fm=true on the SEQ clip"
        );
        assert!(model.seq.baked_fm == Some(true));
    }

    #[test]
    fn leaving_drums_keeps_latched_note_repeat() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        model.drum_repeat_lock = true;
        model.repeat_latched[jambox_core::DrumModel::Kick.index()] = true;
        model.repeat_capture_note[jambox_core::DrumModel::Kick.index()] = 36;
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Kaoss, &mut out);
        let batch = out.take();
        assert!(
            !batch.iter().any(|r| matches!(r, Request::Repeat { .. })),
            "leaving KIT must not stop latched repeats: {batch:?}"
        );
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
    }

    #[test]
    fn repeat_lock_two_pads_retap_independently() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.drum_repeat[jambox_core::DrumModel::Kick.index()] = RepeatDivisionChoice::Eighth;
        model.drum_repeat[jambox_core::DrumModel::Snare.index()] = RepeatDivisionChoice::Eighth;
        let mut out = Outbox::new();
        let lock = model.layout.kit_repeat_lock;
        model.finger_down(1, lock.x + 4, lock.y + 4, &mut out);
        model.finger_up(1, &mut out);
        out.take();
        let kick = model.layout.kit_pad_cell(4);
        let kick_note = 36u8;
        let snare_note = 45u8;
        let snare = (0..16)
            .map(|i| model.layout.kit_pad_cell(i))
            .find(|cell| {
                matches!(
                    model.layout.hit(UiMode::Drums, cell.x + 4, cell.y + 4),
                    Hit::Drum { note, .. } if note == snare_note
                )
            })
            .expect("snare pad cell");
        for (finger, pad) in [(2, kick), (3, snare)] {
            model.finger_down(finger, pad.x + 4, pad.y + 4, &mut out);
            model.finger_up(finger, &mut out);
        }
        out.take();
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
        assert!(model.repeat_latched[jambox_core::DrumModel::Snare.index()]);
        model.finger_down(4, snare.x + 4, snare.y + 4, &mut out);
        model.finger_up(4, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                note: snare_note,
                ..
            }
        )));
        assert!(!model.repeat_latched[jambox_core::DrumModel::Snare.index()]);
        assert!(model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
        model.finger_down(5, kick.x + 4, kick.y + 4, &mut out);
        model.finger_up(5, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Repeat {
                phase: RepeatPhase::Up,
                note: kick_note,
                ..
            }
        )));
        assert!(!model.repeat_latched[jambox_core::DrumModel::Kick.index()]);
    }

    #[test]
    fn home_touch_scroll_reaches_settings() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let settings_idx = crate::layout::HOME_TILES.len() - 1;
        let scroll = model.layout.home_max_scroll(crate::layout::HOME_TILES.len());
        model.home_scroll = scroll;
        let settings = model.layout.home_tile(settings_idx, scroll);
        let px = settings.x + settings.w / 2;
        let py = settings.y + settings.h / 2;
        model.finger_down(1, px, py, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Settings);
    }

    #[test]
    fn settings_probe_toggles_and_writes_log() {
        let _g = crate::probe::ENV_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "pidi-probe-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = dir.join("probe.log");
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PIDI_PROBE_LOG", &path);
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Settings);
        model.status.xruns = 4;
        model.status.callback_frames = 512;
        model.status.callback_micros = 180;
        let mut out = Outbox::new();
        let btn = model.layout.settings_probe;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.probe, "SET→PROBE should latch on");
        assert!(model.status_line.contains("PROBE ON"));
        assert!(model.capture_session().probe);
        let body = std::fs::read_to_string(&path).expect("probe.log");
        assert!(body.contains("xrun=4"), "{body}");
        assert!(body.contains("cb=512/180us"), "{body}");
        model.finger_down(2, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.probe);
        assert!(model.status_line.contains("PROBE OFF"));
        model.note_engine_link(true, &mut out);
        model.note_engine_link(false, &mut out);
        assert_eq!(model.probe_reconnects, 1);
        std::env::remove_var("PIDI_PROBE_LOG");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_power_warn_toggles_and_defaults_off() {
        let mut model = NativeModel::new();
        assert!(!model.power_warn);
        assert!(!model.capture_session().power_warn);
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_power_warn;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.power_warn);
        assert!(model.capture_session().power_warn);
        assert!(model.status_line.contains("on"));
        model.finger_down(2, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.power_warn);
        assert!(model.status_line.contains("off"));
    }

    #[test]
    fn swapping_to_smk_turns_full_vel_off_unless_the_user_set_it() {
        let mut model = NativeModel::new();
        assert!(model.full_vel);
        let mut out = Outbox::new();
        model.apply_midi_ports_with(
            &MidiPortsReply {
                inputs: vec!["SMK-37 Elite".into()],
                input_connected: "SMK-37 Elite".into(),
                ..MidiPortsReply::default()
            },
            Some(&mut out),
        );
        assert!(!model.full_vel);
        assert!(out
            .take()
            .iter()
            .any(|r| matches!(r, Request::FullVel { on: false })));

        model.full_vel = true;
        model.full_vel_profile_default = false; // user overrode Elite default
        model.apply_midi_ports_with(
            &MidiPortsReply {
                inputs: vec!["MPK mini 3".into()],
                input_connected: "MPK mini 3".into(),
                ..MidiPortsReply::default()
            },
            Some(&mut out),
        );
        assert!(
            model.full_vel,
            "a user FULL VEL on the Elite must survive a swap to MPK"
        );
    }

    #[test]
    fn settings_midi_assigns_aftertouch() {
        let mut model = NativeModel::new();
        assert_eq!(model.midi_aftertouch, midi_core::MidiDest::DrumTone);
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let midi = model.layout.settings_midi;
        model.finger_down(1, midi.x + 4, midi.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.midi_panel_open);
        let aftertouch = model.layout.midi_source_row(2);
        model.finger_down(2, aftertouch.x + 4, aftertouch.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.midi_assign_pick, 2);
        let vibrato = midi_core::MidiDest::ALL
            .iter()
            .position(|d| *d == midi_core::MidiDest::Vibrato)
            .unwrap();
        let cell = model.layout.midi_dest_cell(vibrato);
        model.finger_down(3, cell.x + 4, cell.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.midi_aftertouch, midi_core::MidiDest::Vibrato);
        assert_eq!(model.capture_session().midi_aftertouch, midi_core::MidiDest::Vibrato);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign {
                aftertouch: Some(name),
                ..
            } if name == "vibrato"
        )));
        model.finger_down(4, model.layout.midi_close().x + 4, model.layout.midi_close().y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert!(!model.midi_panel_open);
    }

    fn open_midi_panel_for_test(model: &mut NativeModel, out: &mut Outbox) {
        model.set_mode(UiMode::Settings);
        let midi = model.layout.settings_midi;
        model.finger_down(1, midi.x + 4, midi.y + 4, out);
        model.finger_up(1, out);
        assert!(model.midi_panel_open);
    }

    #[test]
    fn stick_range_toggle_defaults_preserve_current_behavior() {
        let model = NativeModel::new();
        assert_eq!(model.midi_stick_x_range, midi_core::StickRange::Bipolar);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Distance);
        assert_eq!(model.midi_range_for(2), midi_core::StickRange::Distance);
    }

    #[test]
    fn midi_panel_range_button_toggles_each_axis_and_tells_the_engine() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        open_midi_panel_for_test(&mut model, &mut out);
        let _ = out.take();

        let y = model.layout.midi_range_cell(1);
        model.finger_down(2, y.x + 4, y.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Bipolar);
        assert_eq!(
            model.midi_stick_x_range,
            midi_core::StickRange::Bipolar,
            "X is untouched"
        );
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign {
                stick_y_range: Some(y),
                stick_x_range: Some(x),
                ..
            } if y == "bipolar" && x == "bipolar"
        )));

        let x = model.layout.midi_range_cell(0);
        model.finger_down(3, x.x + 4, x.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.midi_stick_x_range, midi_core::StickRange::Distance);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign { stick_x_range: Some(x), .. } if x == "distance"
        )));
        assert!(model.status_line.contains("distance"));

        model.finger_down(4, y.x + 4, y.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Distance);
    }

    #[test]
    fn aftertouch_row_has_no_range_button() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        open_midi_panel_for_test(&mut model, &mut out);
        assert_eq!(model.layout.midi_range_cell(2).w, 0);
        let row = model.layout.midi_source_row(2);
        model.finger_down(2, row.x + row.w - 200 - 100, row.y + 20, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.midi_assign_pick, 2);
        assert_eq!(model.midi_stick_x_range, midi_core::StickRange::Bipolar);
        assert_eq!(model.midi_stick_y_range, midi_core::StickRange::Distance);
    }

    #[test]
    fn stick_ranges_persist_through_the_session_and_resync_the_engine() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        open_midi_panel_for_test(&mut model, &mut out);
        let y = model.layout.midi_range_cell(1);
        model.finger_down(2, y.x + 4, y.y + 4, &mut out);
        model.finger_up(2, &mut out);
        let saved = model.capture_session();
        assert_eq!(saved.midi_stick_y_range, midi_core::StickRange::Bipolar);
        let json = serde_json::to_string(&saved).unwrap();
        let back: SessionState = serde_json::from_str(&json).unwrap();

        let mut fresh = NativeModel::new();
        let mut out = Outbox::new();
        fresh.apply_session(&back, &mut out);
        assert_eq!(fresh.midi_stick_y_range, midi_core::StickRange::Bipolar);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign { stick_y_range: Some(y), .. } if y == "bipolar"
        )));
    }

    #[test]
    fn engine_link_resync_resends_the_stick_ranges() {
        let mut model = NativeModel::new();
        model.midi_stick_y_range = midi_core::StickRange::Bipolar;
        let mut out = Outbox::new();
        model.note_engine_link(false, &mut out);
        let _ = out.take();
        model.note_engine_link(true, &mut out);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::MidiAssign { stick_y_range: Some(y), .. } if y == "bipolar"
        )));
    }

    #[test]
    fn settings_full_vel_toggles_and_defaults_on() {
        let mut model = NativeModel::new();
        assert!(model.full_vel);
        assert!(model.capture_session().full_velocity);
        model.set_mode(UiMode::Settings);
        let mut out = Outbox::new();
        let btn = model.layout.settings_full_vel;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.full_vel);
        assert!(!model.capture_session().full_velocity);
        assert!(
            out.take()
                .iter()
                .any(|r| matches!(r, Request::FullVel { on: false })),
            "turning FULL VEL off should tell the engine"
        );
        model.finger_down(2, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.full_vel);
        assert!(model.status_line.contains("ON"));
    }

    #[test]
    fn full_vel_rewrites_every_note_on_including_drums() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(60),
                velocity: Some(40),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.last_midi_activity.contains("v127"),
            "keys should rewrite to 127, got {}",
            model.last_midi_activity
        );
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 9,
                note: Some(36),
                velocity: Some(40),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.last_midi_activity.contains("v127"),
            "drum pads also rewrite to 127, got {}",
            model.last_midi_activity
        );
        model.full_vel = false;
        model.on_midi_notice(
            &MidiNotice {
                kind: "note_on".into(),
                channel: 0,
                note: Some(64),
                velocity: Some(40),
                control: None,
                value: None,
                controller: None,
            },
            &mut out,
        );
        assert!(
            model.last_midi_activity.contains("v40"),
            "off should pass keyboard velocity, got {}",
            model.last_midi_activity
        );
    }

    #[test]
    fn wave_tap_hides_chrome_until_the_next_tap() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Wave);
        let mut out = Outbox::new();
        let area = model.layout.content;
        model.finger_down(1, area.x + area.w / 2, area.y + area.h / 2, &mut out);
        assert!(model.wave_fullscreen, "a tap on the wave should hide the chrome");
        model.finger_up(1, &mut out);
        model.finger_down(2, 8, 8, &mut out);
        assert!(!model.wave_fullscreen, "the next tap should bring the chrome back");
    }

    #[test]
    fn song_play_uses_session_tone_not_wide_open() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-song-tone-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("tone.mid");
        let events = vec![
            jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100),
            jambox_protocol::WireClipEvent::midi(480, false, 0, 60, 0),
        ];
        assert!(crate::songs::write_smf_type0(&path, &events, 960, 120.0));
        let mut model = NativeModel::new();
        model.synth_params[1] = 0.25;
        model.song_files = vec![path];
        model.song_selected = 0;
        let mut out = Outbox::new();
        model.play_selected_song(&mut out);
        let batch = out.take();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::ClipLoad {
                    tone: Some(t),
                    ..
                } if (*t - 0.25).abs() < 1e-6
            )),
            "song play must follow the tone knob, got {batch:?}"
        );
        assert!(
            batch.iter().all(|r| !matches!(
                r,
                Request::ClipLoad {
                    tone: Some(t),
                    ..
                } if (*t - 1.0).abs() < 1e-6
            )),
            "song play must not force filter-open tone=1.0, got {batch:?}"
        );
    }

    #[test]
    fn songs_mode_rescans_library_on_enter() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-songs-rescan-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("fresh-drop.mid"), b"MThd").expect("write mid");
        std::env::set_var("PIDI_SONGS_DIR", &dir);
        let mut model = NativeModel::new();
        model.song_files.clear();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Songs, &mut out);
        std::env::remove_var("PIDI_SONGS_DIR");
        let names: Vec<String> = model
            .song_files
            .iter()
            .filter_map(|p| p.file_name()?.to_str().map(|s| s.to_string()))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            names.iter().any(|n| n == "fresh-drop.mid"),
            "entering SONGS should pick up a newly dropped file, got {names:?}"
        );
        assert!(model.status_line.contains("songs"));
    }

    #[test]
    fn back_closes_synth_vib_and_fx_settings() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Synth);
        model.synth_vib_open = true;
        let back = model.layout.nav_back();
        model.finger_down(1, back.x + 8, back.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.synth_vib_open, "BACK should leave the VIB menu");
        assert_eq!(model.mode, UiMode::Synth);

        model.set_mode(UiMode::Fx);
        model.fx_settings_open = true;
        model.finger_down(1, back.x + 8, back.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.fx_settings_open, "BACK should close FX settings");
        assert_eq!(model.mode, UiMode::Fx);

        model.set_mode(UiMode::Effects);
        model.effects_edit = Some(3);
        model.finger_down(1, back.x + 8, back.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.effects_edit.is_none(), "BACK should close EFFECTS edit");
        assert_eq!(model.mode, UiMode::Effects);
    }

    #[test]
    fn song_viz_opens_from_button_and_closes() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-song-viz-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("viz-demo.mid");
        let events = vec![
            jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100),
            jambox_protocol::WireClipEvent::midi(240, true, 0, 64, 90),
            jambox_protocol::WireClipEvent::midi(480, false, 0, 60, 0),
            jambox_protocol::WireClipEvent::midi(720, false, 0, 64, 0),
        ];
        assert!(crate::songs::write_smf_type0(&path, &events, 960, 120.0));
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Songs);
        model.song_files = vec![path];
        model.song_selected = 0;
        model.clip_quantize = ClipQuantize::Off;
        let viz = model.layout.song_viz;
        model.finger_down(1, viz.x + 8, viz.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            model.song_viz_open,
            "VIZ should open the piano-roll overlay"
        );
        assert_eq!(model.song_viz_notes().len(), 2);
        assert!(model.can_nav_back());
        model.nav_back(&mut out);
        assert!(!model.song_viz_open, "BACK should close the visualizer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn song_playhead_advances_while_playing() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("pidi-song-clock-{stamp}"));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("clock.mid");
        let events = vec![
            jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100),
            jambox_protocol::WireClipEvent::midi(1920, false, 0, 60, 0),
        ];
        assert!(crate::songs::write_smf_type0(&path, &events, 3840, 120.0));
        let mut model = NativeModel::new();
        model.clip_quantize = ClipQuantize::Off;
        model.song_files = vec![path];
        model.song_selected = 0;
        let mut out = Outbox::new();
        model.play_selected_song(&mut out);
        assert!(model.song_playing);
        std::thread::sleep(Duration::from_millis(40));
        model.tick(0.0, &mut out);
        assert!(
            model.song_playhead_tick() > 0,
            "playhead should follow wall-clock time while playing"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seq_beep_button_toggles_cue_and_uploads() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Seq);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        let mut out = Outbox::new();
        let btn = model.layout.seq_cue;
        model.finger_down(1, btn.x + 4, btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.seq.cue_beep, "BEEP should latch on");
        let reqs = out.take();
        assert!(
            reqs.iter().any(|r| matches!(r, Request::SeqCueBeep { enabled: true })),
            "turning BEEP on should sync the engine sine click, got {reqs:?}"
        );
        assert!(
            !reqs.iter().any(|r| matches!(r, Request::ClipLoad { .. })),
            "BEEP must not rewrite the clip, got {reqs:?}"
        );
    }

    #[test]
    fn seq_grid_is_own_page_linked_from_seq() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Seq);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        assert!(model.seq.backbone_grid_allowed());
        let mut out = Outbox::new();

        let grid_btn = model.layout.seq_grid_mode;
        model.finger_down(1, grid_btn.x + 4, grid_btn.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::SeqGrid);
        assert!(model.can_nav_back());

        // Beat-4 snare: place a hit without starting SEQ page PLAY.
        let snare_row = 13usize;
        let beat4 = 12usize;
        let cell = model.layout.seq_backbone_grid_cell(beat4, snare_row);
        let seq_play = model.layout.seq_play;
        assert!(
            !seq_play.contains(cell.x + cell.w / 2, cell.y + cell.h / 2)
                || matches!(
                    model.layout.hit(
                        UiMode::SeqGrid,
                        cell.x + cell.w / 2,
                        cell.y + cell.h / 2
                    ),
                    Hit::SeqBackboneGrid { .. }
                )
        );
        model.finger_down(2, cell.x + cell.w / 2, cell.y + cell.h / 2, &mut out);
        model.finger_up(2, &mut out);
        assert!(
            model
                .seq
                .backbone_grid_cell_on(beat4, snare_row, &model.controller_profile),
            "snare on beat 4 should land on the SeqGrid page"
        );
        assert_eq!(model.mode, UiMode::SeqGrid);

        model.nav_back(&mut out);
        assert_eq!(model.mode, UiMode::Seq);
    }

    #[test]
    fn chrome_rec_after_backbone_starts_overdub() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        assert_eq!(model.seq.state, crate::seq::SeqState::Playing);
        assert_eq!(model.seq.chrome_rec_label(), ("REC", 0x9d0006));

        let mut out = Outbox::new();
        let rec = model.layout.nav_chrome_rec();
        model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.seq.state, crate::seq::SeqState::Overdub);
        assert!(model.seq.is_recording());
        assert_eq!(model.seq.chrome_rec_label(), ("STOP", 0xcc241d));

        let kick = model.layout.kit_pad_cell(4);
        model.finger_down(2, kick.x + 4, kick.y + 4, &mut out);
        assert_eq!(model.seq.recorded_on_notes(), vec![36]);
    }

    fn tap_rect(model: &mut NativeModel, out: &mut Outbox, id: i32, r: crate::layout::Rect) {
        model.finger_down(id, r.x + 4, r.y + 4, out);
        model.finger_up(id, out);
    }

    fn pad_with_one_note() -> PhrasePad {
        crate::phrases::from_wire(
            vec![jambox_protocol::WireClipEvent::midi(0, true, 0, 60, 100)],
            960,
            120.0,
            true,
        )
    }

    fn edit_pad_and_tap_voice(model: &mut NativeModel, out: &mut Outbox, index: usize) -> Vec<Request> {
        model.set_mode(UiMode::Pads);
        let r = model.layout.pads_edit;
        tap_rect(model, out, 1, r);
        let r = model.layout.phrase_cell(index);
        tap_rect(model, out, 2, r);
        let _ = out.take();
        let r = model.layout.pads_voice;
        tap_rect(model, out, 3, r);
        out.take()
    }

    fn clip_load_voice_for(reqs: &[Request], slot: u8) -> Option<jambox_protocol::WireClipVoice> {
        reqs.iter().find_map(|r| match r {
            Request::ClipLoad { slot: s, voice, .. } if *s == slot => *voice,
            _ => None,
        })
    }

    #[test]
    fn voice_button_switches_a_locked_pad_to_follow_and_uploads_it() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[2] = pad_with_one_note();
        model.phrases[2].voice_locked = true;
        model.phrases[2].morph_a = 2;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 2);
        assert!(!model.phrases[2].voice_locked);
        let voice = clip_load_voice_for(&reqs, 2).expect("clip reload");
        assert!(!voice.locked, "engine must be told FOLLOW");
        assert!(model.status_line.contains("FOLLOW"));
    }

    #[test]
    fn voice_button_locks_a_follow_pad_to_the_live_voice_and_fx() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[5] = pad_with_one_note();
        model.phrases[5].voice_locked = false;
        model.morph_a = 3;
        model.morph_b = 4;
        model.synth_params[0] = 0.7;
        model.fx_voice = [0.2, 0.4, 0.6, 0.8, 0.0, 0.0];
        model.release_drift = 0.9;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 5);
        assert!(model.phrases[5].voice_locked);
        let v = clip_load_voice_for(&reqs, 5).expect("clip reload");
        assert!(v.locked);
        assert_eq!((v.morph_a, v.morph_b), (3, 4));
        assert!((v.morph - 0.7).abs() < 1e-6);
        assert!((v.drive - 0.2).abs() < 1e-6);
        assert!((v.delay_mix - 0.4).abs() < 1e-6);
        assert!((v.reverb_mix - 0.6).abs() < 1e-6);
        assert!((v.flanger_mix - 0.8).abs() < 1e-6);
        assert!(v.release_drift.is_some_and(|d| (d - 0.9).abs() < 1e-6));
    }

    #[test]
    fn switching_voice_mode_keeps_a_playing_pad_playing() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[1] = pad_with_one_note();
        model.phrase_playing[1] = true;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 1);
        let load = reqs.iter().position(|r| matches!(r, Request::ClipLoad { slot: 1, .. }));
        let launch = reqs.iter().position(|r| matches!(r, Request::ClipLaunch { slot: 1, .. }));
        assert!(
            matches!((load, launch), (Some(l), Some(c)) if l < c),
            "reload stops the engine slot, so relaunch after it: {reqs:?}"
        );
        assert!(model.phrase_playing[1]);
    }

    #[test]
    fn switching_voice_mode_does_not_start_an_idle_pad() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.phrases[1] = pad_with_one_note();
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 1);
        assert!(!reqs.iter().any(|r| matches!(r, Request::ClipLaunch { .. })));
    }

    #[test]
    fn voice_lock_flag_survives_save_and_load() {
        for locked in [true, false] {
            let mut pad = pad_with_one_note();
            pad.voice_locked = locked;
            let file = crate::phrases::file_from_pad(&pad, 120.0);
            let back = crate::phrases::pad_from_file(&file, 120.0);
            assert_eq!(back.voice_locked, locked);
        }
    }

    #[test]
    fn fm_pad_record_uploads_fm_clip_voice_not_wavetable() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.melody_fm = true;
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.show_pads_edit_chrome();
        model.pads_selected = 3;
        model.pads_recording = Some(3);
        model.pad_rec_started = Some(Instant::now());
        model.push_pad_rec_at(true, 0, 36, 100, 0.0);
        model.push_pad_rec_at(false, 0, 36, 0, 0.4);
        model.finish_pad_record(3, &mut out);
        assert!(model.phrases[3].fm, "pad must store FM flag from live voice");
        let voice = clip_load_voice_for(&out.take(), 3).expect("pad clip upload");
        assert!(voice.fm, "engine upload must request FM, not wavetable");
        assert!(voice.locked);
    }

    #[test]
    fn seq_to_pad_keeps_baked_fm_voice() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.melody_fm = false; // live UI may have left FM
        model.seq.bpm = 120.0;
        model.seq.baked_fm = Some(true);
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 0,
                note: 36,
                velocity: 100,
            }],
            1.0,
        );
        model.finish_seq_to_pad(1, &mut out);
        assert!(model.phrases[1].fm, "SEQ→PAD must prefer baked_fm");
        let voice = clip_load_voice_for(&out.take(), 1).expect("seq→pad upload");
        assert!(voice.fm);
    }

    #[test]
    fn voice_lock_captures_live_fm_flag() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.melody_fm = true;
        model.phrases[4] = pad_with_one_note();
        model.phrases[4].voice_locked = false;
        model.phrases[4].fm = false;
        let reqs = edit_pad_and_tap_voice(&mut model, &mut out, 4);
        assert!(model.phrases[4].voice_locked);
        assert!(model.phrases[4].fm);
        let voice = clip_load_voice_for(&reqs, 4).expect("clip reload");
        assert!(voice.fm);
    }

    #[test]
    fn pad_name_persists_via_name_overlay() {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Pads);
        model.pads_edit = true;
        model.show_pads_edit_chrome();
        model.pads_selected = 2;
        model.phrases[2] = pad_with_one_note();
        model.open_pad_name();
        assert!(model.pad_name_open);
        model.pad_name_buf = "FM BASS".into();
        model.commit_pad_name();
        assert!(!model.pad_name_open);
        assert_eq!(model.phrases[2].name, "FM BASS");
        assert_eq!(
            crate::phrases::pad_title(2, &model.phrases[2]),
            "A3 FM BASS"
        );
    }

    fn seq_launch_grids(reqs: &[Request]) -> Vec<String> {
        reqs.iter()
            .filter_map(|r| match r {
                Request::ClipLaunch { slot, quantize } if *slot == SEQ_CLIP_SLOT => {
                    Some(quantize.clone().unwrap_or_default())
                }
                _ => None,
            })
            .collect()
    }

    fn model_with_seeded_drum_backbone(q: ClipQuantize) -> NativeModel {
        let mut model = NativeModel::new();
        model.set_mode(UiMode::Drums);
        model.clip_quantize = q;
        model.seq.bpm = 120.0;
        model.seq.seed_playing_backbone(
            vec![crate::seq::RecEvent {
                t: 0.0,
                on: true,
                channel: 9,
                note: 36,
                velocity: 100,
            }],
            2.0,
        );
        model
    }

    #[test]
    fn overdub_starts_the_loop_immediately_under_every_quantize_setting() {
        for q in [ClipQuantize::Off, ClipQuantize::Beat, ClipQuantize::Bar] {
            let mut model = model_with_seeded_drum_backbone(q);
            let mut out = Outbox::new();
            let rec = model.layout.nav_chrome_rec();
            model.finger_down(1, rec.x + 4, rec.y + 4, &mut out);
            model.finger_up(1, &mut out);
            assert_eq!(model.seq.state, crate::seq::SeqState::Overdub);
            assert_eq!(
                seq_launch_grids(&out.take()),
                vec!["off".to_string()],
                "{}: take clock starts on the REC press, so the loop must too",
                q.label()
            );
        }
    }

    #[test]
    fn pad_edit_clear_then_tap_empties_that_pad_and_the_engine_slot() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        model.phrases[3] = pad_with_one_note();
        model.phrases[4] = pad_with_one_note();
        model.phrase_playing[3] = true;
        let r = model.layout.pads_edit;
        tap_rect(&mut model, &mut out, 1, r);
        let r = model.layout.pads_clear;
        tap_rect(&mut model, &mut out, 2, r);
        assert!(model.pads_clear_armed);
        let _ = out.take();
        let r = model.layout.phrase_cell(3);
        tap_rect(&mut model, &mut out, 3, r);
        assert!(model.phrases[3].empty);
        assert!(!model.phrase_playing[3]);
        assert!(!model.phrases[4].empty, "only the tapped pad is cleared");
        assert!(!model.pads_clear_armed, "CLEAR disarms after one pad");
        let reqs = out.take();
        assert!(reqs.iter().any(|r| matches!(r, Request::ClipClear { slot: 3 })));
        assert!(!reqs
            .iter()
            .any(|r| matches!(r, Request::ClipClear { slot } if *slot != 3)));
        assert!(
            !reqs.iter().any(|r| matches!(r, Request::ClipLaunch { .. })),
            "clearing must not launch the pad"
        );
    }

    #[test]
    fn pad_clear_arm_is_ignored_in_play_view_and_taps_launch_instead() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Pads);
        model.phrases[0] = pad_with_one_note();
        model.pads_edit = false;
        let clr = model.layout.pads_clear;
        model.finger_down(1, clr.x + 4, clr.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.pads_clear_armed);
        let r = model.layout.phrase_cell(0);
        tap_rect(&mut model, &mut out, 2, r);
        assert!(!model.phrases[0].empty);
    }

    #[test]
    fn play_and_keep_still_follow_the_quantize_setting() {
        for q in [ClipQuantize::Off, ClipQuantize::Beat, ClipQuantize::Bar] {
            let mut model = model_with_seeded_drum_backbone(q);
            let mut out = Outbox::new();
            model.seq.state = crate::seq::SeqState::Stopped;
            let action = model.seq.toggle_play();
            model.apply_seq_action(action, &mut out);
            assert_eq!(seq_launch_grids(&out.take()), vec![q.wire().to_string()]);
        }
    }

    #[test]
    fn on_screen_drum_hits_under_qnt_bar_record_one_note_on_each() {
        let mut model = model_with_seeded_drum_backbone(ClipQuantize::Bar);
        let mut out = Outbox::new();
        let action = model.seq.toggle_record();
        model.apply_seq_action(action, &mut out);
        let kick = model.layout.kit_pad_cell(4);
        let a6 = model.layout.kit_pad_cell(5);
        for (id, cell) in [(1, kick), (2, a6), (3, kick)] {
            model.finger_down(id, cell.x + 4, cell.y + 4, &mut out);
            model.finger_up(id, &mut out);
        }
        assert_eq!(model.seq.recorded_on_notes(), vec![36, 37, 36]);
    }

    #[test]
    fn kaoss_slide_records_seq_gestures_not_midi_notes() {
        let mut model = model_on_kaoss();
        model.kaoss_out = OutMode::Local;
        assert!(matches!(
            model.seq.toggle_record(),
            crate::seq::SeqAction::Stop
        ));
        let mut out = Outbox::new();
        let a = model.layout.kaoss_cell(1, 3);
        let b = model.layout.kaoss_cell(10, 3);
        model.finger_down(1, a.x + 4, a.y + 4, &mut out);
        model.finger_move(1, b.x + 4, b.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(
            model.seq.recorded_on_notes().is_empty(),
            "Kaoss SEQ takes should not flatten to MIDI notes"
        );
        assert!(
            model.seq.recorded_gesture_count() >= 2,
            "slide should record down + move/up"
        );
        match model.seq.toggle_record() {
            crate::seq::SeqAction::Upload { events, .. } => {
                assert!(events.iter().any(|e| e.touch.as_deref() == Some("down")));
            }
            other => panic!("expected gesture upload, got {other:?}"),
        }
    }

    #[test]
    fn map_default_in_is_all_class_compliant_devices() {
        let model = NativeModel::new();
        assert!(
            model.midi_in_filter.is_empty(),
            "empty IN filter means listen to every hardware USB MIDI port"
        );
    }

    #[test]
    fn map_in_opens_picker_and_row_still_selects() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.midi_inputs = vec![
            "Midi Through:Midi Through Port-0 14:0".into(),
            "U2MIDI PRO:U2MIDI PRO MIDI 1 20:0".into(),
            "MPK mini 3".into(),
        ];
        model.switch_mode(UiMode::Ports, &mut out);
        out.take();
        let inn = model.layout.map_in;
        model.finger_down(1, inn.x + 8, inn.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.settings_picker, Some(SettingsPicker::MapIn));
        // index 0 = ALL, then hardware ports (Through skipped): U2MIDI, MPK
        model.apply_settings_picker(1, &mut out);
        assert!(model.midi_in_filter.contains("U2MIDI"));
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::MidiSelect {
                input: Some(ref s),
                ..
            } if s.contains("U2MIDI")
        )));
        model.close_settings_picker();
        let row = model.layout.map_in_row(2);
        model.finger_down(2, row.x + 8, row.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.midi_in_filter.contains("MPK"));
    }

    #[test]
    fn map_test_emits_a_c4() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Ports, &mut out);
        out.take();
        let test = model.layout.map_test;
        model.finger_down(1, test.x + 8, test.y + 8, &mut out);
        model.finger_up(1, &mut out);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::MidiEmit {
                kind,
                note: Some(60),
                ..
            } if kind == "note_on"
        )));
    }

    #[test]
    fn map_channel_grid_sets_fanout() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Map, &mut out);
        out.take();
        let ch1 = model.layout.map_channel_cell(0);
        model.finger_down(1, ch1.x + 8, ch1.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.map_out_edit, Some(0));
        let ch6 = model.layout.map_channel_cell(5);
        model.finger_down(2, ch6.x + 8, ch6.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.channel_map_bits[0], 1 << 5);
        let batch = out.take();
        assert!(batch.iter().any(|r| matches!(
            r,
            Request::ChannelMap { bits } if bits[0] == 1 << 5
        )));
        assert_eq!(
            midi_core::format_fanout_targets(model.channel_map_bits[0], 0).as_deref(),
            Some("6")
        );
        let done = model.layout.map_channel_done();
        model.finger_down(3, done.x + 8, done.y + 8, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.map_out_edit, None);
    }

    #[test]
    fn settings_ports_opens_port_picker() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Settings);
        let ports = model.layout.settings_map;
        model.finger_down(1, ports.x + 8, ports.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Ports);
    }

    #[test]
    fn arp_home_tile_enables_the_engine_and_latches_root_retarget() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        let arp_idx = crate::layout::HOME_TILES
            .iter()
            .position(|(mode, _, _)| *mode == UiMode::Arp)
            .expect("ARP tile");
        let tile = model.layout.home_tile(arp_idx, 0);
        model.finger_down(1, tile.x + 8, tile.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(model.mode, UiMode::Arp);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: true, .. })),
            "entering ARP should arm the engine: {batch:?}"
        );

        let latch = model.layout.arp_tool(0);
        model.finger_down(2, latch.x + 4, latch.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(model.arp.latch);
        let oct_plus = model.layout.arp_tool(5);
        let before = model.arp.octaves;
        model.finger_down(3, oct_plus.x + 4, oct_plus.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert_eq!(model.arp.octaves, before + 1);
        assert_eq!(
            model.status_line,
            format!(
                "ARP octaves {}",
                crate::arp::ArpUi::octaves_display(model.arp.octaves)
            )
        );
        let empty = model.layout.arp_step(8, 16);
        let len = model.arp.len;
        model.finger_down(4, empty.x + 4, empty.y + 4, &mut out);
        model.finger_up(4, &mut out);
        assert_eq!(
            model.arp.len, len,
            "far empty slots must not grow the pattern"
        );
        let batch = out.take();
        assert!(batch
            .iter()
            .any(|r| matches!(r, Request::SetArp { latch: true, .. })));
    }

    #[test]
    fn leave_arp_mode_keeps_latched_arp_running() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Arp, &mut out);
        model.arp.latch = true;
        assert!(!model.arp.feed_outside, "default OVER: no outside feed");
        model.arp.len = 3;
        model.arp.steps[0] = 0;
        model.arp.steps[1] = 4;
        model.arp.steps[2] = 7;
        out.take();

        model.switch_mode(UiMode::Synth, &mut out);
        let batch = out.take();
        assert!(
            !batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: false, .. })),
            "latched leave must not disable the engine: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::SetArp {
                    enabled: true,
                    latch: true,
                    capture: false,
                    ..
                }
            )),
            "default OVER leave must keep playback and disarm capture: {batch:?}"
        );
        assert!(
            !batch.iter().any(|r| matches!(r, Request::AllNotesOff)),
            "latched leave must not silence: {batch:?}"
        );
        assert!(model.arp.latch);
        assert_eq!(model.mode, UiMode::Synth);

        model.switch_mode(UiMode::Arp, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::SetArp {
                    enabled: true,
                    latch: true,
                    capture: true,
                    ..
                }
            )),
            "re-enter should reaffirm enabled+latch+capture: {batch:?}"
        );
        assert!(model.arp.latch);
        assert!(model.status_line.contains("LATCH"));
        assert_eq!(model.arp.len, 3);
        assert_eq!(&model.arp.steps[..3], &[0, 4, 7]);
    }

    #[test]
    fn leave_arp_with_feed_keeps_capture_armed() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Arp, &mut out);
        model.arp.latch = true;
        model.arp.feed_outside = true;
        out.take();

        model.switch_mode(UiMode::Chords, &mut out);
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::SetArp {
                    enabled: true,
                    latch: true,
                    capture: true,
                    ..
                }
            )),
            "FEED leave must keep capture armed: {batch:?}"
        );
    }

    #[test]
    fn arp_feed_outside_toggle_on_tool_row() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Arp);
        assert!(!model.arp.feed_outside);
        let feed = model.layout.arp_tool(1);
        assert_eq!(
            model.layout.hit(UiMode::Arp, feed.x + 4, feed.y + 4),
            Hit::ArpFeedOutside
        );
        model.finger_down(1, feed.x + 4, feed.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.arp.feed_outside);
        assert!(model.status_line.contains("FEED"));
        model.finger_down(2, feed.x + 4, feed.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.arp.feed_outside);
        assert!(model.status_line.contains("OVER"));
    }

    #[test]
    fn leave_arp_mode_stops_unlatched_arp() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.switch_mode(UiMode::Arp, &mut out);
        assert!(!model.arp.latch);
        out.take();

        model.switch_mode(UiMode::Home, &mut out);
        let batch = out.take();
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: false, .. })),
            "unlatched leave must disable the engine: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(r, Request::AllNotesOff)),
            "unlatched leave must silence: {batch:?}"
        );
    }

    #[test]
    fn panic_disables_latched_arp() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.arp.latch = true;
        model.panic_ui_state(&mut out);
        let batch = out.take();
        assert!(!model.arp.latch);
        assert!(
            batch
                .iter()
                .any(|r| matches!(r, Request::SetArp { enabled: false, .. })),
            "panic must disarm the arp engine: {batch:?}"
        );
    }

    fn rects_disjoint(a: Rect, b: Rect) -> bool {
        a.w <= 0
            || b.w <= 0
            || a.h <= 0
            || b.h <= 0
            || a.x + a.w <= b.x
            || b.x + b.w <= a.x
            || a.y + a.h <= b.y
            || b.y + b.h <= a.y
    }

    fn tap(model: &mut NativeModel, id: i32, rect: Rect, out: &mut Outbox) {
        model.finger_down(id, rect.x + rect.w / 2, rect.y + rect.h / 2, out);
        model.finger_up(id, out);
    }

    #[test]
    fn kaoss_footer_hold_labels_and_bpm_sheet() {
        let layout = Layout::new();
        assert!(
            layout.kaoss_hold.w >= 9 * 6 * 2 + 4,
            "HOLD NOTE needs scale-2 width, got {}",
            layout.kaoss_hold.w
        );
        assert!(
            layout.kaoss_fx_hold.w >= 7 * 6 * 2 + 4,
            "HOLD FX needs scale-2 width, got {}",
            layout.kaoss_fx_hold.w
        );
        assert!(layout.kaoss_hold.h >= 44 && layout.kaoss_fx_hold.h >= 44);
        assert!(layout.kaoss_bpm.h >= 44);
        assert!(rects_disjoint(layout.kaoss_hold, layout.kaoss_fx_hold));
        assert!(rects_disjoint(layout.kaoss_hold, layout.kaoss_oct_up));
        assert!(rects_disjoint(layout.kaoss_bpm, layout.kaoss_gate));
        assert!(rects_disjoint(layout.kaoss_bpm, layout.kaoss_full));
        assert!(rects_disjoint(layout.kaoss_full, layout.kaoss_settings_btn));
        for (name, rect) in [
            ("hold", layout.kaoss_hold),
            ("fx", layout.kaoss_fx_hold),
            ("bpm", layout.kaoss_bpm),
        ] {
            assert!(rect.x >= 0 && rect.y >= 0, "{name}");
            assert!(rect.x + rect.w <= 800 && rect.y + rect.h <= 480, "{name}");
        }
        assert_eq!(
            layout.hit(
                UiMode::Kaoss,
                layout.kaoss_hold.x + 4,
                layout.kaoss_hold.y + 4
            ),
            Hit::KaossHold
        );
        assert_eq!(
            layout.hit(
                UiMode::Kaoss,
                layout.kaoss_fx_hold.x + layout.kaoss_fx_hold.w - 4,
                layout.kaoss_fx_hold.y + 4
            ),
            Hit::KaossFxHold
        );
        assert_eq!(
            layout.hit(
                UiMode::Kaoss,
                layout.kaoss_bpm.x + layout.kaoss_bpm.w / 2,
                layout.kaoss_bpm.y + layout.kaoss_bpm.h / 2
            ),
            Hit::KaossBpm
        );
        let pad = layout.kaoss;
        assert!(matches!(
            layout.hit(UiMode::Kaoss, pad.x + pad.w / 2, pad.y + pad.h / 2),
            Hit::Kaoss { .. }
        ));
        // Former ±1/±5 cluster lived on this footer row. Those hits must be gone.
        let footer_y = layout.kaoss_bpm.y + layout.kaoss_bpm.h / 2;
        for x in (0..800).step_by(4) {
            assert!(
                !matches!(
                    layout.hit(UiMode::Kaoss, x, footer_y),
                    Hit::KaossBpmUp
                        | Hit::KaossBpmDown
                        | Hit::KaossBpmUp5
                        | Hit::KaossBpmDown5
                        | Hit::KaossBpmUp10
                        | Hit::KaossBpmDown10
                ),
                "old BPM nudge still hits the footer at x={x}"
            );
        }
        for (negative, step) in [
            (true, 10),
            (false, 10),
            (true, 5),
            (false, 5),
            (true, 1),
            (false, 1),
        ] {
            let btn = layout.kaoss_bpm_nudge_btn(negative, step);
            assert!(btn.h >= 44 && btn.y + btn.h <= 480);
            assert!(layout.content.contains(btn.x + 2, btn.y + 2));
        }
        let value = layout.kaoss_bpm_value_btn();
        let done = layout.kaoss_bpm_done_btn();
        assert!(rects_disjoint(value, layout.kaoss_bpm_nudge_btn(false, 10)));
        assert!(rects_disjoint(done, layout.kaoss_bpm_nudge_btn(false, 1)));
        assert!(done.y + done.h <= 480);

        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        let bpm_btn = model.layout.kaoss_bpm;
        tap(&mut model, 1, bpm_btn, &mut out);
        assert!(model.kaoss_bpm_open);
        assert!(!model.kaoss_bpm_numpad);
        let mid_x = model.layout.kaoss.x + model.layout.kaoss.w / 2;
        let mid_y = model.layout.kaoss.y + model.layout.kaoss.h / 2;
        let sheet_hit = model.layout.hit_kaoss_bpm(mid_x, mid_y, false);
        assert!(
            !matches!(
                sheet_hit,
                Hit::KaossBpmUp | Hit::KaossBpmDown | Hit::KaossBpmUp5 | Hit::KaossBpmDown5
            ),
            "pad center must not keep the old BPM cluster, got {sheet_hit:?}"
        );
        model.finger_down(2, mid_x, mid_y, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.kaoss_touching, "BPM sheet covers the pad");
        assert_eq!(model.bpm, 120.0);

        let nudge_up10 = model.layout.kaoss_bpm_nudge_btn(false, 10);
        tap(&mut model, 3, nudge_up10, &mut out);
        assert_eq!(model.bpm, 130.0);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Tempo { bpm } if (*bpm - 130.0).abs() < 0.01
        )));
        model.bpm = KAOSS_BPM_MIN;
        let nudge_down1 = model.layout.kaoss_bpm_nudge_btn(true, 1);
        tap(&mut model, 4, nudge_down1, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MIN);
        model.bpm = KAOSS_BPM_MAX;
        tap(&mut model, 5, nudge_up10, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MAX);
        out.take();

        let value_btn = model.layout.kaoss_bpm_value_btn();
        tap(&mut model, 6, value_btn, &mut out);
        assert!(model.kaoss_bpm_numpad);
        for (i, digit) in [9u8, 9, 9].into_iter().enumerate() {
            let key = model.layout.kaoss_bpm_numpad_key((digit as usize) - 1);
            tap(&mut model, 7 + i as i32, key, &mut out);
        }
        let ok_key = model.layout.kaoss_bpm_numpad_key(11);
        tap(&mut model, 10, ok_key, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MAX, "999 must not apply");
        assert!(model.kaoss_bpm_numpad);
        assert!(
            model.status_line.contains("40"),
            "status should name the range, got {}",
            model.status_line
        );
        assert!(out
            .take()
            .iter()
            .all(|r| !matches!(r, Request::Tempo { .. })));

        let cancel_key = model.layout.kaoss_bpm_numpad_key(12);
        tap(&mut model, 11, cancel_key, &mut out);
        assert!(!model.kaoss_bpm_numpad);
        assert!(model.kaoss_bpm_open);
        assert_eq!(model.bpm, KAOSS_BPM_MAX);

        tap(&mut model, 12, value_btn, &mut out);
        tap(&mut model, 13, ok_key, &mut out);
        assert_eq!(model.bpm, KAOSS_BPM_MAX, "empty OK must not apply");
        assert!(model.kaoss_bpm_numpad);
        assert!(model.status_line.contains("40"));

        for (n, index) in [0usize, 10, 10].into_iter().enumerate() {
            let key = model.layout.kaoss_bpm_numpad_key(index);
            tap(&mut model, 20 + n as i32, key, &mut out);
        }
        let del_key = model.layout.kaoss_bpm_numpad_key(9);
        let five_key = model.layout.kaoss_bpm_numpad_key(4);
        tap(&mut model, 23, del_key, &mut out);
        tap(&mut model, 24, five_key, &mut out);
        tap(&mut model, 25, ok_key, &mut out);
        assert_eq!(model.bpm, 105.0, "100 then DEL then 5 is 105");
        assert!(!model.kaoss_bpm_numpad);
        assert!(model.kaoss_bpm_open);
        assert!(out.take().iter().any(|r| matches!(
            r,
            Request::Tempo { bpm } if (*bpm - 105.0).abs() < 0.01
        )));

        let done_btn = model.layout.kaoss_bpm_done_btn();
        tap(&mut model, 26, done_btn, &mut out);
        assert!(!model.kaoss_bpm_open);

        tap(&mut model, 27, bpm_btn, &mut out);
        tap(&mut model, 28, value_btn, &mut out);
        assert!(model.kaoss_bpm_numpad);
        let back = model.layout.nav_back();
        model.finger_down(29, back.x + 4, back.y + 4, &mut out);
        model.finger_up(29, &mut out);
        assert!(!model.kaoss_bpm_numpad, "back leaves the tempo sheet");
        assert!(model.kaoss_bpm_open);
        model.finger_down(30, back.x + 4, back.y + 4, &mut out);
        model.finger_up(30, &mut out);
        assert!(!model.kaoss_bpm_open, "back closes the tempo sheet");

        tap(&mut model, 31, bpm_btn, &mut out);
        let power = model.layout.nav_power();
        model.finger_down(30, power.x + 4, power.y + 4, &mut out);
        model.finger_up(30, &mut out);
        assert!(model.power_menu_open, "power still wins over the sheet");
        assert!(!model.kaoss_bpm_open);
    }

    #[test]
    fn home_edit_button_toggles_layout_editor() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        assert!(!model.home_edit);
        assert_eq!(
            model.home_tile_order,
            crate::layout::default_home_tile_order()
        );
        let edit = model.layout.home_edit_btn(model.home_scroll);
        model.finger_down(1, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.home_edit);
        model.finger_down(2, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(2, &mut out);
        assert!(!model.home_edit);
    }

    #[test]
    fn home_edit_drag_scrolls_chrome_with_tiles_instead_of_tapping() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let edit = model.layout.home_edit_btn(0);
        let start_y = edit.y + 4;
        model.finger_down(1, edit.x + 4, start_y, &mut out);
        model.finger_move(1, edit.x + 4, start_y - 40, &mut out);
        model.finger_up(1, &mut out);
        assert!(!model.home_edit, "drag on EDIT must scroll, not toggle");
        assert!(
            model.home_scroll >= 30,
            "home chrome scroll should track the drag, got {}",
            model.home_scroll
        );
        let edit_now = model.layout.home_edit_btn(model.home_scroll);
        assert!(
            edit_now.y < edit.y,
            "EDIT button must move with the tiles"
        );
    }

    #[test]
    fn kaoss_settings_drag_on_button_scrolls_without_activating() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.open_kaoss_settings();
        assert!(model.kaoss_settings_open);
        let before_show_all = model.kaoss_show_all;
        let btn = model
            .layout
            .kaoss_settings_row(Layout::KAOSS_SET_SHOW_ALL_Y, 0, 48);
        let start_y = btn.y + 8;
        model.finger_down(1, btn.x + 8, start_y, &mut out);
        model.finger_move(1, btn.x + 8, start_y - 50, &mut out);
        model.finger_up(1, &mut out);
        assert_eq!(
            model.kaoss_show_all, before_show_all,
            "drag starting on a settings button must not toggle it"
        );
        assert!(
            model.kaoss_settings_scroll >= 40,
            "expected scroll from button drag, got {}",
            model.kaoss_settings_scroll
        );
    }

    #[test]
    fn kaoss_settings_tap_on_button_still_activates() {
        let mut model = model_on_kaoss();
        let mut out = Outbox::new();
        model.open_kaoss_settings();
        let before = model.kaoss_show_all;
        let btn = model
            .layout
            .kaoss_settings_row(Layout::KAOSS_SET_SHOW_ALL_Y, 0, 48);
        model.finger_down(1, btn.x + 8, btn.y + 8, &mut out);
        model.finger_up(1, &mut out);
        assert_ne!(model.kaoss_show_all, before);
        assert_eq!(model.kaoss_settings_scroll, 0);
    }

    #[test]
    fn home_tile_drag_reorders_and_session_roundtrips() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Home);
        let edit = model.layout.home_edit_btn(model.home_scroll);
        model.finger_down(1, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(1, &mut out);
        assert!(model.home_edit);

        let from = model.home_tile_order.iter().position(|m| *m == UiMode::Kaoss)
            .expect("kaoss");
        let to = 0usize;
        assert_ne!(from, to);
        let src = model.layout.home_grid_for(model.home_tile_order.len())
            .cell_rect(from, 0);
        let dst = model.layout.home_grid_for(model.home_tile_order.len())
            .cell_rect(to, 0);
        model.finger_down(2, src.x + 8, src.y + 8, &mut out);
        // Move past scroll thresh so the gesture becomes a drag.
        model.finger_move(2, src.x + 8, src.y + 8 - 20, &mut out);
        model.finger_move(2, dst.x + 8, dst.y + 8, &mut out);
        model.finger_up(2, &mut out);
        assert_eq!(model.home_tile_order[0], UiMode::Kaoss);

        // DONE persists.
        model.finger_down(3, edit.x + 4, edit.y + 4, &mut out);
        model.finger_up(3, &mut out);
        assert!(!model.home_edit);

        let saved = model.capture_session();
        assert_eq!(saved.home_tiles.first().map(String::as_str), Some("kaoss"));
        let mut fresh = NativeModel::new();
        fresh.apply_session(&saved, &mut out);
        assert_eq!(fresh.home_tile_order[0], UiMode::Kaoss);
        assert_eq!(fresh.home_tile_order.len(), crate::layout::HOME_TILES.len());
        // Tapping slot 0 now opens Kaoss.
        fresh.set_mode(UiMode::Home);
        let tile = fresh
            .layout
            .home_grid_for(fresh.home_tile_order.len())
            .cell_rect(0, 0);
        fresh.finger_down(4, tile.x + 8, tile.y + 8, &mut out);
        fresh.finger_up(4, &mut out);
        assert_eq!(fresh.mode, UiMode::Kaoss);
    }

    #[test]
    fn home_tile_order_merges_new_shipping_tiles_on_load() {
        let mut out = Outbox::new();
        let mut s = NativeModel::new().capture_session();
        // Pretend an older build only knew a few tiles.
        s.home_tiles = vec!["kaoss".into(), "synth".into()];
        let mut model = NativeModel::new();
        model.apply_session(&s, &mut out);
        assert_eq!(model.home_tile_order[0], UiMode::Kaoss);
        assert_eq!(model.home_tile_order[1], UiMode::Synth);
        assert_eq!(model.home_tile_order.len(), crate::layout::HOME_TILES.len());
        assert!(model.home_tile_order.contains(&UiMode::Wave));
        assert!(model.home_tile_order.contains(&UiMode::Settings));
    }

    #[test]
    fn kaoss_destroy_scream_drives_isolator_and_drive() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let scream = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "scream")
            .expect("scream program");
        model.set_kaoss_program(scream, &mut out);
        let prog = kaoss_ui::program(model.kaoss_program);
        assert!(prog.uses_punch_destroy());
        let pad = model.layout.kaoss;
        // Left side + top → LPF isolator + drive scream.
        model.finger_down(1, pad.x + pad.w / 8, pad.y + 8, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_LPF as usize] > 0.2,
            "left X should engage LPF"
        );
        assert!(model.fx_voice[0] > 0.5, "top Y should raise drive");
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_LPF
            )),
            "expected punch LPF: {batch:?}"
        );
        model.finger_up(1, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_LPF as usize] < 0.05
                || !model.punch_armed[jambox_core::PUNCH_LPF as usize],
            "lift should spring Punch isolator"
        );
    }

    #[test]
    fn kaoss_destroy_vinyl_drives_tape_and_crush() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let vinyl = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vinyl")
            .expect("vinyl program");
        model.set_kaoss_program(vinyl, &mut out);
        let pad = model.layout.kaoss;
        // Right-ish + top → tape slowdown + crush.
        model.finger_down(1, pad.x + (pad.w * 3) / 4, pad.y + 8, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_TAPE as usize] > 0.4,
            "right X should raise TAPE"
        );
        assert!(
            model.punch_amount[jambox_core::PUNCH_CRUSH as usize] > 0.5,
            "top Y should raise CRUSH"
        );
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_TAPE
            )),
            "expected punch TAPE: {batch:?}"
        );
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_CRUSH
            )),
            "expected punch CRUSH: {batch:?}"
        );
        model.finger_up(1, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_TAPE as usize] < 0.05
                || !model.punch_armed[jambox_core::PUNCH_TAPE as usize],
            "lift should spring Punch tape"
        );
    }

    #[test]
    fn kaoss_destroy_drop_drives_drop_and_isolator() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let drop = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "drop")
            .expect("drop program");
        model.set_kaoss_program(drop, &mut out);
        let pad = model.layout.kaoss;
        // Far right + bottom-ish Y → drop amount + HPF isolator (Y above center).
        model.finger_down(1, pad.x + (pad.w * 7) / 8, pad.y + pad.h / 8, &mut out);
        assert!(
            model.punch_amount[jambox_core::PUNCH_DROP as usize] > 0.5,
            "right X should raise DROP"
        );
        assert!(
            model.punch_amount[jambox_core::PUNCH_HPF as usize] > 0.2
                || model.punch_amount[jambox_core::PUNCH_LPF as usize] > 0.2,
            "Y off-center should engage isolator"
        );
        let batch = out.take();
        assert!(
            batch.iter().any(|r| matches!(
                r,
                Request::PunchFx {
                    slot: s,
                    ..
                } if *s == jambox_core::PUNCH_DROP
            )),
            "expected punch DROP: {batch:?}"
        );
        model.finger_up(1, &mut out);
    }

    #[test]
    fn kaoss_destroy_scream_index_stable_after_slice_retirement() {
        // SCREAM was appended before SLICE; VINYL takes the old SLICE index so
        // saved kaoss_program / favs for SCREAM keep working.
        let scream = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "scream")
            .expect("scream");
        let vinyl = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "vinyl")
            .expect("vinyl");
        assert_eq!(vinyl, scream + 1, "VINYL replaces retired SLICE slot");
        assert!(!kaoss_ui::KAOSS_PROGRAMS.iter().any(|p| p.id == "slice"));
    }

    #[test]
    fn kaoss_prog_favs_assign_recall_clear_and_persist() {
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        // Fav chips only hit while program select is open.
        model.toggle_kaoss_picker(KaossPicker::Program);
        // Clear F1 so assign path is exercised.
        model.kaoss_prog_favs[0] = kaoss_ui::KAOSS_FAV_EMPTY;
        let lead = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "lead")
            .unwrap();
        model.set_kaoss_program(lead, &mut out);
        let f1 = model.layout.kaoss_fav_cell(0);
        tap(&mut model, 1, f1, &mut out);
        assert_eq!(model.kaoss_prog_favs[0] as usize, lead);

        let filter = kaoss_ui::KAOSS_PROGRAMS
            .iter()
            .position(|p| p.id == "filter")
            .unwrap();
        model.set_kaoss_program(filter, &mut out);
        tap(&mut model, 2, f1, &mut out);
        assert_eq!(model.kaoss_program, lead, "F1 should recall LEAD");

        tap(&mut model, 3, f1, &mut out);
        assert_eq!(
            model.kaoss_prog_favs[0],
            kaoss_ui::KAOSS_FAV_EMPTY,
            "tap active fav clears"
        );

        model.kaoss_prog_favs[0] = filter as u16;
        let saved = model.capture_session();
        assert_eq!(saved.kaoss_prog_favs[0] as usize, filter);
        let mut fresh = NativeModel::new();
        fresh.apply_session(&saved, &mut out);
        assert_eq!(fresh.kaoss_prog_favs[0] as usize, filter);
    }

    #[test]
    fn kaoss_pan_status_lines_name_their_category() {
        use kaoss_ui::KaossProgramFilter;
        let mut model = NativeModel::new();
        let mut out = Outbox::new();
        model.set_mode(UiMode::Kaoss);
        let abs = |id: &str| {
            kaoss_ui::KAOSS_PROGRAMS
                .iter()
                .position(|p| p.id == id)
                .unwrap()
        };
        let (fx_pan, midi_pan) = (abs("sweep"), abs("pan"));

        for (filter, target, want) in [
            (KaossProgramFilter::Fx, fx_pan, "program FX PAN"),
            (KaossProgramFilter::Midi, midi_pan, "program MIDI PAN"),
        ] {
            model.kaoss_prog_filter = filter;
            model.toggle_kaoss_picker(KaossPicker::Program);
            let row = kaoss_ui::program_picker_index(model.kaoss_show_all, filter, target)
                .expect("PAN listed under its own filter");
            model.apply_kaoss_picker(row, &mut out);
            assert_eq!(model.kaoss_program, target);
            assert_eq!(model.status_line, want);
        }

        model.toggle_kaoss_picker(KaossPicker::Program);
        model.kaoss_prog_favs[0] = kaoss_ui::KAOSS_FAV_EMPTY;
        model.kaoss_prog_favs[1] = kaoss_ui::KAOSS_FAV_EMPTY;
        let (f1, f2) = (model.layout.kaoss_fav_cell(0), model.layout.kaoss_fav_cell(1));
        tap(&mut model, 1, f1, &mut out);
        assert_eq!(model.status_line, "F1 ← MIDI PAN");
        model.set_kaoss_program(fx_pan, &mut out);
        tap(&mut model, 2, f2, &mut out);
        assert_eq!(model.status_line, "F2 ← FX PAN");
        tap(&mut model, 3, f1, &mut out);
        assert_eq!(model.kaoss_program, midi_pan);
        assert_eq!(model.status_line, "F1 → MIDI PAN");
    }
}
