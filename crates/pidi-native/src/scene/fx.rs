use super::*;
use super::helpers::*;

pub(crate) fn draw_fx(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let clear = layout.punch_clear();
    let lock = layout.punch_lock();
    let source = layout.punch_source();
    let pads = layout.punch_pads();
    let set = layout.punch_set();
    let punch_live = model.punch_active();
    let buf = jambox_core::PunchSource::from_u8(model.punch_source);
    scene.fill_rect(
        lock,
        if model.punch_grabbing {
            0xfe8019
        } else if model.punch_locked {
            0xb16286
        } else {
            0x3c3836
        },
    );
    scene.text_centered(lock, "GRAB", 0xffffff, 2);
    scene.fill_rect(
        source,
        match buf {
            jambox_core::PunchSource::Keys => 0x689d6a,
            jambox_core::PunchSource::Drums => 0xd79921,
            jambox_core::PunchSource::Mic => 0x458588,
            jambox_core::PunchSource::Seq => 0x689d6a,
        },
    );
    scene.text_centered(source, buf.label(), 0xffffff, 2);
    scene.fill_rect(
        pads,
        if model.punch_pads_fx {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        pads,
        if model.punch_pads_fx {
            "PAD FX"
        } else {
            "DRUMS"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(
        set,
        if model.fx_settings_open {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(set, "SET", 0xffffff, 2);
    scene.fill_rect(clear, if punch_live { 0xcc241d } else { 0x3c3836 });
    scene.text_centered(clear, "CLEAR", 0xffffff, 2);
    const PUNCH_COLOR: [u32; Layout::PUNCH_PAD_COUNT] = [
        0xfb4934, 0xfe8019, 0xd79921, 0xb8bb26, 0x8ec07c, 0x458588, 0xb16286, 0xcc241d,
    ];
    for index in 0..Layout::PUNCH_PAD_COUNT {
        let cell = layout.punch_pad_cell(index);
        let amount = model.punch_amount[index];
        let armed = model.punch_armed[index];
        scene.fill_rect(cell, if armed { PUNCH_COLOR[index] } else { 0x1a1a22 });
        scene.fill_rect(
            Rect {
                x: cell.x + 3,
                y: cell.y + 3,
                w: cell.w - 6,
                h: cell.h - 6,
            },
            0x1d2021,
        );
        let track = layout.punch_pad_track(index);
        let fill_top = layout.punch_y_for_amount(index, amount).round() as i32;
        scene.fill_rect(
            Rect {
                x: track.x,
                y: fill_top,
                w: track.w,
                h: track.y + track.h - fill_top,
            },
            if armed { PUNCH_COLOR[index] } else { 0x3c3836 },
        );
        if model.punch_grid_mode == jambox_core::PunchGridMode::Beat
            && jambox_core::punch_slot_has_grid(index)
        {
            let line_color = if armed { 0xfbf1c7 } else { 0x7c6f64 };
            let label_color = if armed { 0xfbf1c7 } else { 0xa89984 };
            for tick in jambox_core::PUNCH_GRID_TICKS {
                // Two pixels centered on the exact divider row.
                let y = layout.punch_y_for_amount(index, tick).round() as i32 - 1;
                scene.fill_rect(
                    Rect {
                        x: cell.x + 8,
                        y,
                        w: cell.w - 16,
                        h: 2,
                    },
                    line_color,
                );
            }
            for (band, label) in jambox_core::PUNCH_GRID_LABELS.iter().enumerate() {
                let (low, high) = jambox_core::punch_grid_band(band);
                let mid_y = layout.punch_y_for_amount(index, 0.5 * (low + high));
                let y = (mid_y - 4.0).round() as i32;
                scene.text_scaled(cell.x + 10, y, label, label_color, 1);
            }
        }
        scene.text(
            cell.x + 8,
            cell.y + 6,
            jambox_core::PUNCH_LABELS[index],
            if armed { 0xfbf1c7 } else { 0xa89984 },
        );
    }
}
pub(crate) fn draw_effects(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(
        layout.settings_fx_target,
        match model.fx_target {
            crate::model::FxEditTarget::Bus => 0x458588,
            crate::model::FxEditTarget::Voice => 0xb16286,
            crate::model::FxEditTarget::DrumGroup => 0xd79921,
        },
    );
    scene.text_centered(
        layout.settings_fx_target,
        match model.fx_target {
            crate::model::FxEditTarget::Bus => "BUS",
            crate::model::FxEditTarget::Voice => "VOICE",
            crate::model::FxEditTarget::DrumGroup => "DRUMS",
        },
        0xffffff,
        2,
    );
    let scope_on = model.fx_target == crate::model::FxEditTarget::Voice;
    scene.fill_rect(
        layout.settings_fx_voice_scope,
        if scope_on {
            model.fx_voice_scope.color()
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.settings_fx_voice_scope,
        if scope_on {
            model.fx_voice_scope.label()
        } else {
            "VOX"
        },
        0xffffff,
        2,
    );
    let inserts = match model.fx_target {
        crate::model::FxEditTarget::Bus => &model.fx_bus,
        crate::model::FxEditTarget::Voice => model.voice_fx_sliders(),
        crate::model::FxEditTarget::DrumGroup => &model.fx_drum,
    };
    let insert_color = match model.fx_target {
        crate::model::FxEditTarget::Bus => 0x458588,
        crate::model::FxEditTarget::Voice => 0xb16286,
        crate::model::FxEditTarget::DrumGroup => 0xd79921,
    };
    for index in 0..Layout::FX_INSERT_COUNT {
        let track = layout.settings_fx_slider(index);
        helpers::draw_row_slider(
            scene,
            track,
            NativeModel::FX_INSERT_LABELS[index],
            inserts[index],
            insert_color,
            None,
        );
        let edit = layout.effects_edit_btn(index);
        let open = model.effects_edit == Some(index);
        scene.fill_rect(edit, if open { 0x458588 } else { 0x3c3836 });
        scene.text_centered(edit, "EDIT", 0xffffff, 2);
    }
}
pub(crate) fn draw_effects_edit(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let effect = model.effects_edit.unwrap_or(0);
    let title = NativeModel::FX_INSERT_LABELS
        .get(effect)
        .copied()
        .unwrap_or("FX");
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(panel_x(layout), HUD_H + 16, title, 0xfbf1c7, 2);
    scene.text(
        panel_x(layout) + 160,
        HUD_H + 20,
        &format!("{} · fine tune", model.fx_target.label()),
        0xa89984,
    );
    let params = NativeModel::effect_detail_params(effect);
    let color = match model.fx_target {
        crate::model::FxEditTarget::Bus => 0x458588,
        crate::model::FxEditTarget::Voice => 0xb16286,
        crate::model::FxEditTarget::DrumGroup => 0xd79921,
    };
    for (i, (name, label)) in params.iter().enumerate() {
        let track = layout.effects_detail_slider(i);
        let value = model.effect_detail_value(name);
        helpers::draw_row_slider(scene, track, label, value, color, None);
    }
    let close = layout.effects_edit_close();
    scene.fill_rect(close, 0x458588);
    scene.text_centered(close, "DONE", 0xffffff, 2);
}
pub(crate) fn draw_fx_settings(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let panel = layout.content;
    scene.fill_rect(panel, 0x111111);
    scene.text_scaled(panel.x + 24, panel.y + 16, "FX SET", 0xfbf1c7, 2);
    let prio = layout.punch_prio();
    let rpt = layout.punch_rpt_mode();
    let grid = layout.punch_grid_mode();
    let after = layout.punch_aftertouch();
    let dry = layout.punch_dry();
    let close = layout.punch_settings_close();
    scene.fill_rect(prio, 0x3c3836);
    scene.text_centered(
        prio,
        &format!("PRIO {}", model.punch_buffer_prio.label()),
        0xffffff,
        2,
    );
    scene.fill_rect(
        rpt,
        if model.punch_rpt_mode == jambox_core::PunchRptMode::Hold {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(rpt, model.punch_rpt_mode.label(), 0xffffff, 2);
    scene.fill_rect(
        grid,
        if model.punch_grid_mode == jambox_core::PunchGridMode::Beat {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(grid, model.punch_grid_mode.label(), 0xffffff, 2);
    scene.fill_rect(
        after,
        if model.punch_aftertouch {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        after,
        if model.punch_aftertouch {
            "AFTERTOUCH"
        } else {
            "AT OFF"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(
        dry,
        if model.punch_dry {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        dry,
        if model.punch_dry { "DRY" } else { "DRY OFF" },
        0xffffff,
        2,
    );
    scene.fill_rect(close, 0x504945);
    scene.text_centered(close, "CLOSE", 0xffffff, 2);
    scene.text_cell(
        Rect {
            x: panel.x + 24,
            y: panel.y + panel.h - 36,
            w: panel.w - 48,
            h: 16,
        },
        "BEAT locks 1/4–1/32. SMOOTH loops the whole capture at the bottom.",
        0xa89984,
        2,
        TextAlign::Left,
    );
}
pub(crate) fn draw_env(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.text_scaled(
        layout.content.x + 16,
        layout.content.y + 10,
        "ENVELOPE · all voices",
        0xfbf1c7,
        2,
    );
    const LABELS: [&str; Layout::ENV_SLIDER_COUNT] = ["ATTACK", "DECAY", "SUSTAIN", "RELEASE"];
    const COLORS: [u32; Layout::ENV_SLIDER_COUNT] = [0x458588, 0xd79921, 0x689d6a, 0xb16286];
    let values = [
        model.synth_params[3],
        model.env_decay,
        model.env_sustain,
        model.synth_params[4],
    ];
    helpers::draw_adsr_plot(scene, layout.env_plot(), values);
    for index in 0..Layout::ENV_SLIDER_COUNT {
        helpers::draw_column_slider(
            scene,
            layout.env_slider(index),
            LABELS[index],
            values[index],
            COLORS[index],
            2,
        );
    }
}
pub(crate) fn draw_mix(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 8,
        "MIX",
        0xfbf1c7,
        2,
    );
    const BUS: [(&str, u32); 6] = [
        ("KEYS", 0x689d6a),
        ("DRUMS", 0xd79921),
        ("DRM", 0xfb4934),
        ("KEY", 0xb16286),
        ("KSS", 0x8ec07c),
        ("MIC", 0x458588),
    ];
    let bus_values = [
        model.synth_params[2],
        model.drum_level,
        (model.seq_drum_level / 2.0).clamp(0.0, 1.0),
        (model.seq_level / 2.0).clamp(0.0, 1.0),
        (model.seq_kaoss_level / 2.0).clamp(0.0, 1.0),
        model.input_level,
    ];
    for index in 0..Layout::MIX_BUS_COUNT {
        let track = layout.mix_bus_slider(index);
        scene.fill_rect(track, 0x20202c);
        scene.text_cell(
            Rect {
                x: track.x,
                y: track.y - 18,
                w: track.w,
                h: 16,
            },
            BUS[index].0,
            0xc0c0d0,
            2,
            TextAlign::Center,
        );
        let fill_h = (track.h as f32 * bus_values[index]) as i32;
        let fill = Rect {
            x: track.x + 4,
            y: track.y + track.h - fill_h,
            w: track.w - 8,
            h: fill_h,
        };
        scene.fill_rect(fill, BUS[index].1);
    }
    scene.text_scaled(
        layout.content.x + 340,
        layout.content.y + 8,
        "PADS",
        0xfbf1c7,
        2,
    );
    for index in 0..16 {
        let cell = layout.mix_pad_cell(index);
        let pad = &model.phrases[index];
        let playing = !pad.empty && model.phrase_playing[index];
        if playing {
            scene.fill_rect(cell, 0x689d6a);
            scene.fill_rect(
                Rect {
                    x: cell.x + 3,
                    y: cell.y + 3,
                    w: cell.w - 6,
                    h: cell.h - 6,
                },
                0x1d2021,
            );
        } else {
            scene.fill_rect(cell, if pad.empty { 0x1a1a22 } else { 0x20202c });
        }
        let label = phrases::pad_label(index);
        let label_color = if pad.empty {
            0x665c54
        } else if playing {
            0xb8bb26
        } else {
            0xc0c0d0
        };
        let label_rect = Rect {
            x: cell.x + 4,
            y: cell.y + 4,
            w: if playing { cell.w - 30 } else { cell.w - 8 },
            h: 16,
        };
        scene.text_cell(label_rect, &label, label_color, 2, TextAlign::Left);
        if playing {
            scene.text_cell(
                Rect {
                    x: cell.x + cell.w - 26,
                    y: cell.y + 4,
                    w: 22,
                    h: 16,
                },
                "ON",
                0xb8bb26,
                2,
                TextAlign::Right,
            );
        }
        if pad.empty {
            continue;
        }
        let fill_t = (pad.gain / 2.0).clamp(0.0, 1.0);
        let fill_h = ((cell.h - 18) as f32 * fill_t) as i32;
        let fill = Rect {
            x: cell.x + 6,
            y: cell.y + cell.h - fill_h - 4,
            w: cell.w - 12,
            h: fill_h,
        };
        scene.fill_rect(fill, if playing { 0x689d6a } else { 0xd79921 });
    }
}
pub(crate) fn draw_log(scene: &mut Scene, model: &NativeModel) {
    let c = model.layout.content;
    scene.text(c.x + 16, c.y + 16, "ENGINE LOG", 0xfbf1c7);
    scene.text(
        c.x + 16,
        c.y + 40,
        &format!(
            "cb {}/{}us  xrun {}  drop {}  rel {}  rpt {}{}",
            model.status.callback_frames,
            model.status.callback_micros,
            model.status.xruns,
            model.status.command_drops,
            model.status.emergency_releases,
            model.status.active_repeats,
            if model.probe { "  PROBE" } else { "" },
        ),
        0xa0a0b8,
    );
    let log_y = c.y + 70;
    if model.throttle.power_fault() {
        scene.text(
            c.x + 16,
            c.y + 58,
            &model.throttle.log_line(),
            if model.throttle.power_fault_now() {
                0xfb4934
            } else {
                0xfabd2f
            },
        );
    }
    for (i, line) in model
        .log_lines
        .iter()
        .rev()
        .skip(model.log_scroll)
        .take(10)
        .enumerate()
    {
        scene.text(c.x + 16, log_y + (i as i32) * 18, line, 0xd5c4a1);
    }
    scene.fill_rect(model.layout.log_clear, 0x504945);
    scene.text(
        model.layout.log_clear.x + 48,
        model.layout.log_clear.y + 16,
        "CLEAR",
        0xffffff,
    );
    scene.fill_rect(model.layout.log_all_off, 0x9d0006);
    scene.text(
        model.layout.log_all_off.x + 40,
        model.layout.log_all_off.y + 16,
        "ALL OFF",
        0xffffff,
    );
}
