use super::*;
use super::helpers::*;

pub(crate) fn draw_kaoss(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;

    if model.kaoss_color_picker_open {
        kaoss::draw_kaoss_color_picker(scene, model);
        return;
    }

    if model.kaoss_bpm_open {
        if model.kaoss_bpm_numpad {
            kaoss::draw_kaoss_bpm_numpad(scene, model);
        } else {
            kaoss::draw_kaoss_bpm_sheet(scene, model);
        }
        return;
    }

    if model.kaoss_settings_open {
        kaoss::draw_kaoss_settings(scene, model);
        return;
    }

    if let Some(kind) = model.kaoss_picker {
        scene.fill_rect(layout.kaoss, 0x08040a);
        let filter = model.kaoss_prog_filter;
        let n = kaoss_ui::picker_count(kind, model.kaoss_show_all, filter);
        let grid = layout.kaoss_picker_grid(kind, n, model.kaoss_show_all);
        let selected = match kind {
            kaoss_ui::KaossPicker::Program => kaoss_ui::program_picker_index(
                model.kaoss_show_all,
                filter,
                model.kaoss_program,
            )
            .unwrap_or(usize::MAX),
            kaoss_ui::KaossPicker::Scale => {
                kaoss_ui::scale_picker_index(model.kaoss_show_all, model.kaoss_scale_index)
            }
            kaoss_ui::KaossPicker::Key => model.kaoss_key as usize,
            kaoss_ui::KaossPicker::Octave => usize::MAX, // dual-select below
            kaoss_ui::KaossPicker::Gate => model.kaoss_gate,
        };
        if matches!(kind, kaoss_ui::KaossPicker::Program) {
            for (i, chip) in kaoss_ui::KaossProgramFilter::ALL.iter().enumerate() {
                let cell = layout.kaoss_prog_filter_chip(i);
                let on = *chip == filter;
                let fill = if on {
                    chip.selected_color()
                } else {
                    0x3c3836
                };
                scene.button(cell, fill);
                scene.text_centered(cell, chip.label(), 0xffffff, 1);
            }
            let hint_y = layout.kaoss.y + Layout::KAOSS_PROG_FILTER_H + 2;
            scene.text(
                layout.kaoss.x + 8,
                hint_y,
                "NOTE plays · FX sculpts · MIDI = USB CC",
                0xa89984,
            );
        } else {
            scene.text(
                layout.kaoss.x + 8,
                layout.kaoss.y + 4,
                if matches!(kind, kaoss_ui::KaossPicker::Octave) {
                    "start C + width · tap outside to close"
                } else {
                    "drag to scroll"
                },
                0xa89984,
            );
        }
        let oct_start = kaoss_ui::root_octave_index(model.kaoss_root_midi);
        let oct_wide =
            kaoss_ui::ROOT_OCTAVE_MIDI.len() + (model.kaoss_octaves as usize).saturating_sub(1);
        let midi_dim = !model.kaoss_out.includes_usb();
        let view = grid.viewport;
        // The clip trims tile fills, but it keeps any glyph that is partly inside,
        // so a half-scrolled row only gets text that fits wholly in the grid.
        // Otherwise cut names land on the filter chips or the fav strip.
        let text_fits = |top: i32, h: i32| top >= view.y && top + h <= view.y + view.h;
        scene.set_clip(view);
        for index in grid.visible_range(model.kaoss_picker_scroll) {
            let cell = grid.cell_rect(index, model.kaoss_picker_scroll);
            if cell.y + cell.h < view.y || cell.y > view.y + view.h {
                continue;
            }
            let on = if matches!(kind, kaoss_ui::KaossPicker::Octave) {
                index == oct_start || index == oct_wide
            } else {
                index == selected
            };
            let fill = if matches!(kind, kaoss_ui::KaossPicker::Program) {
                let prog = kaoss_ui::program_at(model.kaoss_show_all, filter, index);
                let dim_midi = midi_dim
                    && prog.category() == kaoss_ui::KaossProgramCategory::Midi
                    && !on;
                if on {
                    prog.picker_selected_color()
                } else if dim_midi {
                    prog.picker_dim_color()
                } else {
                    prog.picker_color()
                }
            } else if on {
                0x458588
            } else {
                0x2a2a38
            };
            scene.button(cell, fill);
            let label = kaoss_ui::picker_label(kind, index, model.kaoss_show_all, filter);
            let label_h = scene.measure_text(&label, 2).1;
            if text_fits(cell.y + (cell.h - label_h).max(0) / 2, label_h) {
                scene.text_centered(cell, &label, 0xffffff, 2);
            }
            if matches!(kind, kaoss_ui::KaossPicker::Program) {
                let prog = kaoss_ui::program_at(model.kaoss_show_all, filter, index);
                let tag = prog.family_tag();
                let tag_h = scene
                    .measure_text(tag, scene.font_style.default_text_scale())
                    .1;
                if text_fits(cell.y + 4, tag_h) {
                    scene.text(
                        cell.x + 4,
                        cell.y + 4,
                        tag,
                        if on { 0xfbf1c7 } else { 0xebdbb2 },
                    );
                }
            }
        }
        scene.clear_clip();
    } else {
        let prog = kaoss_ui::program(model.kaoss_program);
        scene.fill_rect(layout.kaoss, 0x08040a);
        if model.kaoss_viz_style.is_glow() {
            kaoss::draw_kaoss_glow(scene, layout.kaoss, model);
        } else {
            for row in 0..LED_ROWS {
                for col in 0..LED_COLS {
                    let cell = layout.kaoss_cell(col, row);
                    let color = model.cell(col, row);
                    if color != 0 {
                        scene.fill(
                            cell.x as f32,
                            cell.y as f32,
                            (cell.w - 1) as f32,
                            (cell.h - 1) as f32,
                            color,
                        );
                    }
                }
            }
        }
        kaoss::draw_kaoss_axes(scene, layout.kaoss, model);
        // Note HUD uses overlay rect so it clears the Punch strip (56px).
        kaoss::draw_kaoss_note_readout(
            scene,
            layout.kaoss_overlay_rect(model.kaoss_punch_link.is_some()),
            model,
        );
        // Punch link strip: rack lives on the right edge, not in PROG.
        if let Some(index) = model.kaoss_punch_link {
            let strip = layout.kaoss_punch_strip();
            scene.fill_rect(strip, 0x1d2021);
            let fill_h = ((strip.h as f32) * model.punch_amount[index].clamp(0.0, 1.0)) as i32;
            if fill_h > 0 {
                scene.fill_rect(
                    crate::layout::Rect {
                        x: strip.x,
                        y: strip.y + strip.h - fill_h,
                        w: strip.w,
                        h: fill_h,
                    },
                    if model.punch_armed[index] {
                        0xcc241d
                    } else {
                        0x504945
                    },
                );
            }
            scene.text(
                strip.x + 4,
                strip.y + 8,
                jambox_core::PUNCH_LABELS[index],
                0xfbf1c7,
            );
        }
        // Corner family cue on the play surface (picker already tags every tile).
        // Product rule: pad = gesture instrument; Punch = rack.
        let cue = if let Some(index) = model.kaoss_punch_link {
            if prog.note {
                format!("NOTE · strip={}", jambox_core::PUNCH_LABELS[index])
            } else {
                format!("FX · strip={}", jambox_core::PUNCH_LABELS[index])
            }
        } else if prog.note {
            "NOTE · pad plays".into()
        } else if prog.category() == kaoss_ui::KaossProgramCategory::Midi {
            if model.kaoss_out.includes_usb() {
                "MIDI · USB gestures".into()
            } else {
                "MIDI · needs USB out".into()
            }
        } else if prog.uses_punch_destroy() {
            format!("DESTROY · {} (Punch DSP)", prog.label)
        } else {
            "FX · latch a note first".into()
        };
        let cue_color = match prog.category() {
            kaoss_ui::KaossProgramCategory::Note => 0x8ec07c,
            kaoss_ui::KaossProgramCategory::Fx => 0xfe8019,
            kaoss_ui::KaossProgramCategory::Midi => 0xd3869b,
        };
        scene.text(
            layout.kaoss.x + 8,
            layout.kaoss.y + 8,
            &cue,
            cue_color,
        );
    }

    let prog = kaoss_ui::program(model.kaoss_program);
    let scale = jambox_core::kaoss_scale(model.kaoss_scale_index as usize);
    let key = jambox_core::NOTE_NAMES[model.kaoss_key as usize];
    let oct = format!(
        "{}·{}",
        kaoss_ui::midi_note_label(model.kaoss_root_midi),
        model.kaoss_octaves
    );
    let gate = kaoss_ui::gate(model.kaoss_gate).label;

    // Fav chips only while the program picker is open (layout synced to match).
    if layout.kaoss_favs.w > 0
        && matches!(model.kaoss_picker, Some(kaoss_ui::KaossPicker::Program))
    {
        for i in 0..kaoss_ui::KAOSS_FAV_SLOTS {
            let cell = layout.kaoss_fav_cell(i);
            let fav = model.kaoss_prog_favs[i];
            let active = fav != kaoss_ui::KAOSS_FAV_EMPTY
                && fav as usize % kaoss_ui::KAOSS_PROGRAMS.len() == model.kaoss_program;
            let fill = if fav == kaoss_ui::KAOSS_FAV_EMPTY {
                0x1d2021
            } else if active {
                kaoss_ui::program(fav as usize).picker_selected_color()
            } else {
                kaoss_ui::program(fav as usize).chrome_color()
            };
            scene.button(cell, fill);
            let label = if fav == kaoss_ui::KAOSS_FAV_EMPTY {
                format!("F{}", i + 1)
            } else {
                kaoss_ui::program(fav as usize).display_label()
            };
            scene.text_centered(cell, &label, 0xffffff, 1);
        }
    }

    if layout.kaoss_prog.w > 0 {
        let button = layout.kaoss_prog;
        let tag = prog.family_tag();
        scene.button(button, prog.chrome_color());
        // Tiny family chip so LEAD vs ECHO (and FX PAN vs MIDI PAN) is obvious
        // without opening PROG. The name is centered in the band under the chip
        // so a long name or a wide tag ("MIDI") never runs into it.
        scene.text(button.x + 4, button.y + 2, tag, 0xfbf1c7);
        let tag_h = scene
            .measure_text(tag, scene.font_style.default_text_scale())
            .1;
        // +2 gap: smooth glyph quads reach a pixel past the measured line height.
        let tag_bottom = 2 + tag_h + 2;
        let name_band = Rect {
            x: button.x,
            y: button.y + tag_bottom,
            w: button.w,
            h: button.h - tag_bottom,
        };
        scene.text_centered(name_band, prog.label, 0xffffff, 2);
        scene.button(layout.kaoss_scale, 0x458588);
        scene.text_centered(layout.kaoss_scale, scale.label, 0xffffff, 2);
        scene.button(layout.kaoss_key, 0x3c3836);
        scene.text_centered(layout.kaoss_key, &format!("KEY {key}"), 0xffffff, 2);
        if layout.kaoss_oct_down.w > 0 {
            scene.button(layout.kaoss_oct_down, 0x504945);
            scene.text_centered(layout.kaoss_oct_down, "-", 0xffffff, 2);
        }
        scene.button(layout.kaoss_oct, 0x3c3836);
        scene.text_centered(layout.kaoss_oct, &oct, 0xffffff, 2);
        if layout.kaoss_oct_up.w > 0 {
            scene.button(layout.kaoss_oct_up, 0x504945);
            scene.text_centered(layout.kaoss_oct_up, "+", 0xffffff, 2);
        }
        scene.button(
            layout.kaoss_hold,
            if model.kaoss_hold { 0xd79921 } else { 0x3c3836 },
        );
        scene.text_centered(layout.kaoss_hold, "HOLD NOTE", 0xffffff, 2);
        if layout.kaoss_fx_hold.w > 0 {
            scene.button(
                layout.kaoss_fx_hold,
                if model.kaoss_fx_hold {
                    0xd79921
                } else {
                    0x3c3836
                },
            );
            scene.text_centered(layout.kaoss_fx_hold, "HOLD FX", 0xffffff, 2);
        }
    }

    if layout.kaoss_gate.w > 0 {
        scene.button(layout.kaoss_gate, 0x3c3836);
        scene.text_centered(layout.kaoss_gate, gate, 0xffffff, 2);
        if layout.kaoss_bpm.w > 0 {
            scene.button(layout.kaoss_bpm, 0x3c3836);
            scene.text_centered(
                layout.kaoss_bpm,
                &format!("BPM {:.0}", model.bpm),
                0xffffff,
                2,
            );
        }
        scene.button(
            layout.kaoss_full,
            if model.kaoss_full { 0x689d6a } else { 0x458588 },
        );
        scene.text_centered(
            layout.kaoss_full,
            if model.kaoss_full { "EXIT" } else { "FULL" },
            0xffffff,
            2,
        );
        scene.button(layout.kaoss_settings_btn, model.kaoss_fx_target.color());
        scene.text_centered(
            layout.kaoss_settings_btn,
            model.kaoss_fx_target.set_label(),
            0xffffff,
            2,
        );
        if layout.kaoss_punch_link.w > 0 {
            let linked = model.kaoss_punch_link;
            scene.button(
                layout.kaoss_punch_link,
                if linked.is_some() { 0xcc241d } else { 0x3c3836 },
            );
            let label = match linked {
                Some(i) => jambox_core::PUNCH_LABELS[i],
                None => "PUNCH",
            };
            scene.text_centered(layout.kaoss_punch_link, label, 0xffffff, 2);
        }
    }

    if layout.kaoss_full.w > 0 && layout.kaoss_gate.w == 0 {
        // FULL PAD mode — exit control only via bottom-edge hold.
    }
}
pub(crate) fn draw_kaoss_bpm_sheet(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.text(c.x + 16, c.y + 12, "TEMPO", 0xfbf1c7);
    if !model.status_line.is_empty() {
        scene.text(c.x + 120, c.y + 12, &model.status_line, 0xa89984);
    }
    let value = layout.kaoss_bpm_value_btn();
    scene.button(value, 0x1d2021);
    scene.text_centered(value, &format!("{:.0}", model.bpm), 0xfbf1c7, 4);
    for (negative, step, label) in [
        (true, 10, "-10"),
        (false, 10, "+10"),
        (true, 5, "-5"),
        (false, 5, "+5"),
        (true, 1, "-1"),
        (false, 1, "+1"),
    ] {
        let btn = layout.kaoss_bpm_nudge_btn(negative, step);
        scene.button(btn, 0x3c3836);
        scene.text_centered(btn, label, 0xffffff, 2);
    }
    let done = layout.kaoss_bpm_done_btn();
    scene.button(done, 0x458588);
    scene.text_centered(done, "DONE", 0xffffff, 2);
}
pub(crate) fn draw_kaoss_bpm_numpad(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.text(c.x + 16, c.y + 8, "ENTER BPM", 0xfbf1c7);
    let display = layout.kaoss_bpm_numpad_display();
    scene.button(display, 0x1d2021);
    let shown = if model.kaoss_bpm_digits.is_empty() {
        "—".to_string()
    } else {
        model.kaoss_bpm_digits.clone()
    };
    scene.text_centered(display, &shown, 0xfbf1c7, 4);
    let labels = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "DEL", "0", "OK",
    ];
    for (index, label) in labels.iter().enumerate() {
        let key = layout.kaoss_bpm_numpad_key(index);
        let fill = if *label == "OK" { 0x458588 } else { 0x3c3836 };
        scene.button(key, fill);
        scene.text_centered(key, label, 0xffffff, 2);
    }
    let cancel = layout.kaoss_bpm_numpad_key(12);
    scene.button(cancel, 0x504945);
    scene.text_centered(cancel, "CANCEL", 0xffffff, 2);
}
pub(crate) fn draw_kaoss_settings(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let scroll = model.kaoss_settings_scroll;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.set_clip(c);
    scene.text(c.x + 8, c.y + 8 - scroll, "KAOSS settings", 0xfbf1c7);
    scene.text(c.x + c.w - 80, c.y + 8 - scroll, "SCROLL", 0xa89984);

    let wipe = layout.kaoss_settings_row(Layout::KAOSS_SET_WIPE_Y, scroll, 48);
    scene.button(wipe, 0x9d0006);
    scene.text_centered(wipe, "WIPE FX", 0xffffff, 2);

    for (i, dest) in crate::session::KaossFxTarget::ALL.iter().enumerate() {
        let cell = layout.kaoss_settings_third_row(Layout::KAOSS_SET_FX_Y, scroll, i, 48);
        let on = *dest == model.kaoss_fx_target;
        scene.button(cell, if on { dest.color() } else { 0x3c3836 });
        scene.text_centered(cell, dest.label(), 0xffffff, 2);
    }

    let show_all = layout.kaoss_settings_row(Layout::KAOSS_SET_SHOW_ALL_Y, scroll, 48);
    scene.button(
        show_all,
        if model.kaoss_show_all {
            0xd79921
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        show_all,
        if model.kaoss_show_all {
            "ALL SCALES"
        } else {
            "CURATED"
        },
        0xffffff,
        2,
    );

    let axes = layout.kaoss_settings_half_row(Layout::KAOSS_SET_AXES_Y, scroll, true, 48);
    scene.button(
        axes,
        if model.kaoss_show_axis_labels {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        axes,
        if model.kaoss_show_axis_labels {
            "AXES: ON"
        } else {
            "AXES: OFF"
        },
        0xffffff,
        2,
    );

    let grid = layout.kaoss_settings_half_row(Layout::KAOSS_SET_AXES_Y, scroll, false, 48);
    scene.button(
        grid,
        if model.kaoss_show_grid_lines {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        grid,
        if model.kaoss_show_grid_lines {
            "GRID: ON"
        } else {
            "GRID: OFF"
        },
        0xffffff,
        2,
    );

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_VIZ_Y - 16 - scroll,
        "PAD VIZ",
        0xa89984,
    );
    let cells = layout.kaoss_settings_half_row(Layout::KAOSS_SET_VIZ_Y, scroll, true, 48);
    scene.button(
        cells,
        if model.kaoss_viz_style.is_cells() {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(cells, "CELLS", 0xffffff, 2);
    let glow = layout.kaoss_settings_half_row(Layout::KAOSS_SET_VIZ_Y, scroll, false, 48);
    scene.button(
        glow,
        if model.kaoss_viz_style.is_glow() {
            0xb16286
        } else {
            0x3c3836
        },
    );
    scene.text_centered(glow, "GLOW", 0xffffff, 2);

    let color_btn = layout.kaoss_settings_row(Layout::KAOSS_SET_COLOR_Y, scroll, 48);
    let color_label = kaoss_viz::pad_color_label(model.kaoss_mono_color);
    let swatch = if kaoss_viz::pad_color_is_rainbow(model.kaoss_mono_color) {
        0xb16286
    } else {
        let (mh, ms) = kaoss_viz::pad_color_hs(model.kaoss_mono_color).unwrap_or((0.93, 0.88));
        kaoss_viz::hsv_color(mh, ms.max(0.35), 0.85)
    };
    scene.button(color_btn, swatch);
    scene.text_centered(color_btn, &format!("COLOR · {color_label}"), 0xffffff, 2);

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_GRID_Y - 16 - scroll,
        "GRID LINES",
        0xa89984,
    );
    let grid_row = layout.kaoss_settings_row(Layout::KAOSS_SET_GRID_Y, scroll, 48);
    let third = (grid_row.w - 16) / 3;
    let minus = Rect {
        x: grid_row.x,
        y: grid_row.y,
        w: third,
        h: grid_row.h,
    };
    let plus = Rect {
        x: grid_row.x + third * 2 + 16,
        y: grid_row.y,
        w: third,
        h: grid_row.h,
    };
    let label = Rect {
        x: grid_row.x + third + 8,
        y: grid_row.y,
        w: third,
        h: grid_row.h,
    };
    scene.button(minus, 0x3c3836);
    scene.text_centered(minus, "-", 0xffffff, 2);
    scene.fill_rect(label, 0x1d2021);
    scene.text_centered(
        label,
        &format!("{} px", model.kaoss_grid_width),
        0xfbf1c7,
        2,
    );
    scene.button(plus, 0x3c3836);
    scene.text_centered(plus, "+", 0xffffff, 2);

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_OUT_Y - 16 - scroll,
        "OUT",
        0xa89984,
    );
    for (i, mode) in [
        crate::session::OutMode::Local,
        crate::session::OutMode::Usb,
        crate::session::OutMode::Both,
    ]
    .iter()
    .enumerate()
    {
        let cell_w = (c.w - 16) / 3;
        let r = Rect {
            x: c.x + 8 + i as i32 * cell_w + 2,
            y: c.y + Layout::KAOSS_SET_OUT_Y - scroll + 2,
            w: cell_w - 4,
            h: 44,
        };
        let on = *mode == model.kaoss_out;
        scene.button(r, if on { mode.color() } else { 0x3c3836 });
        scene.text_centered(r, mode.short_label(), 0xffffff, 2);
    }

    scene.text(
        c.x + 8,
        c.y + Layout::KAOSS_SET_CHANNEL_Y - 16 - scroll,
        "MIDI channel",
        0xa89984,
    );
    for ch in 0..16 {
        let cell = layout.kaoss_settings_channel(ch, Layout::KAOSS_SET_CHANNEL_Y, scroll);
        let on = ch as u8 == model.kaoss_channel;
        scene.button(cell, if on { 0x458588 } else { 0x3c3836 });
        scene.text_centered(cell, &format!("{}", ch + 1), 0xffffff, 2);
    }
    scene.clear_clip();
}
pub(crate) fn draw_kaoss_color_picker(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    scene.text(c.x + 8, c.y + 12, "PAD COLOR", 0xfbf1c7);
    scene.text(c.x + 8, c.y + 32, "applies to CELLS and GLOW", 0xa89984);
    for i in 0..kaoss_viz::pad_color_count() {
        let cell = layout.kaoss_color_pick_cell(i);
        let on = i == model.kaoss_mono_color;
        let fill = if kaoss_viz::pad_color_is_rainbow(i) {
            if on {
                0xb16286
            } else {
                0x504945
            }
        } else {
            let (h, s) = kaoss_viz::pad_color_hs(i).unwrap_or((0.93, 0.88));
            let v = if on { 0.92 } else { 0.55 };
            kaoss_viz::hsv_color(h, s.max(0.35), v)
        };
        scene.button(cell, fill);
        let label = kaoss_viz::pad_color_label(i);
        scene.text_centered(cell, label, 0xffffff, 2);
    }
    let done = layout.kaoss_color_done();
    scene.button(done, 0x458588);
    scene.text_centered(done, "DONE", 0xffffff, 2);
}
pub(crate) fn draw_kaoss_glow(scene: &mut Scene, pad: crate::layout::Rect, model: &NativeModel) {
    let t = model.kaoss_viz_time();
    let pulse = kaoss_viz::viz_pulse(t, model.bpm, model.kaoss_gate_flash());
    let hold = model.kaoss_hold && model.kaoss_touching;
    let amp_max = model.kaoss_glow_amp();
    let color_idx = model.kaoss_mono_color;
    let wash_hue = kaoss_viz::glow_ring_hue(color_idx, 0.35, t);
    let wash_sat = kaoss_viz::glow_ring_sat(color_idx) * 0.6;

    // Mostly dark membrane with a faint under-wash (idle or held).
    let wash_v = (0.025 + 0.04 * pulse + if hold { 0.02 } else { 0.0 }) * (0.55 + 0.45 * amp_max);
    scene.fill_rect(pad, kaoss_viz::hsv_color(wash_hue, wash_sat * 0.55, wash_v));

    let pad_w = pad.w as f32;
    let pad_h = pad.h as f32;
    let cols = kaoss_viz::GLOW_FIELD_COLS;
    let rows = kaoss_viz::GLOW_FIELD_ROWS;
    let cell_w = pad_w / cols as f32;
    let cell_h = pad_h / rows as f32;
    let touches = &model.kaoss_glow;

    for row in 0..rows {
        // row 0 at bottom of pad (matches CELLS / finger Y = 0 at bottom).
        let ny = (row as f32 + 0.5) / rows as f32;
        let py = pad.y as f32 + pad_h - (row as f32 + 1.0) * cell_h;
        for col in 0..cols {
            let nx = (col as f32 + 0.5) / cols as f32;
            let field = kaoss_viz::glow_field_at(nx, ny, pad_w, pad_h, touches);
            if field < 0.04 {
                continue;
            }
            let hue = kaoss_viz::glow_ring_hue(color_idx, field, t);
            let color = kaoss_viz::glow_sample(hue, 1.0, field, pulse);
            let px = pad.x as f32 + col as f32 * cell_w;
            scene.fill(px, py, cell_w.max(1.0), cell_h.max(1.0), color);
        }
    }
}
pub(crate) fn draw_kaoss_axes(scene: &mut Scene, pad: crate::layout::Rect, model: &NativeModel) {
    let prog = kaoss_ui::program(model.kaoss_program);
    if model.kaoss_show_grid_lines {
        kaoss::draw_kaoss_grid(scene, pad, model, prog.note);
    }
    if model.kaoss_show_axis_labels {
        let bend = prog.y_param == "pitch_bend";
        let y_label = match prog.y_param {
            "tone" => "Y TONE",
            "morph" => "Y MORPH",
            "vib" | "vibrato_always" => "Y VIB",
            "tone_lfo" => "Y RATE",
            "level" => "Y LEVEL",
            "release" => "Y DECAY",
            "attack" => "Y ATTACK",
            "delay_mix" => "Y DLY MIX",
            "reverb_mix" => "Y REVERB",
            "octave" => "Y OCTAVE",
            "drive" => "Y DRIVE",
            "delay_fb" => "Y FB",
            "reverb_size" => "Y SIZE",
            "delay_time" => "Y DLY T",
            "pitch_bend" => "Y BEND",
            "flanger_mix" => "Y FLANGE",
            "expr" => "Y EXPR",
            "bright" => "Y BRIGHT",
            "pressure" => "Y PRESS",
            "glide" => "Y GLIDE",
            "mod" => "Y MOD",
            "punch_slice" => "Y SLICE",
            "punch_crush" => "Y CRUSH",
            "punch_rpt" => "Y RPT",
            "punch_tape" => "Y TAPE",
            "punch_drop" => "Y DROP",
            "isolator" => "Y ISOL",
            "sweep" => {
                if prog.x_param == Some("sweep") {
                    ""
                } else {
                    "Y L/R"
                }
            }
            "width" => "Y WIDTH",
            _ => "Y",
        };
        let x_label = if prog.note {
            "X PITCH"
        } else {
            match prog.x_param {
                Some("tone") => "X TONE",
                Some("delay_time") => "X DLY T",
                Some("drive") => "X DRIVE",
                Some("attack") => "X ATTACK",
                Some("delay_mix") => "X ECHO",
                Some("reverb_size") => "X SIZE",
                Some("flanger_rate") | Some("vibrato_rate") => "X RATE",
                Some("reso") => "X RESO",
                Some("pan") => "X PAN",
                Some("sweep") => "X L/R",
                Some("isolator") => "X ISOL",
                Some("punch_slice") => "X SLICE",
                Some("punch_crush") => "X CRUSH",
                Some("punch_rpt") => "X RPT",
                Some("punch_tape") => "X TAPE",
                Some("punch_drop") => "X DROP",
                _ => "X",
            }
        };
        if !y_label.is_empty() {
            scene.text_scaled(pad.x + 6, pad.y + pad.h / 2 - 20, y_label, 0xd3869b, 2);
        }
        // Bottom edge of the pad (Tk parity). Footer chrome starts below the pad gap.
        let x_label_y = if bend {
            pad.y + pad.h / 2 - 10
        } else {
            pad.y + pad.h - 22
        };
        scene.text_scaled(pad.x + pad.w / 2 - 40, x_label_y, x_label, 0xd3869b, 2);
    }
}
pub(crate) fn draw_kaoss_grid(
    scene: &mut Scene,
    pad: crate::layout::Rect,
    model: &NativeModel,
    note_program: bool,
) {
    let regular = model.kaoss_grid_width.clamp(1, 6) as f32;
    let octave_w = regular + 1.0;

    // Horizontal guides at 25 / 50 / 75% of pad Y (brighter midline).
    for &(frac, color) in &[(0.25_f32, 0x3a1528_u32), (0.50, 0x5b203c), (0.75, 0x3a1528)] {
        let stroke = if (frac - 0.5).abs() < 0.001 {
            octave_w
        } else {
            regular
        };
        let y = pad.y as f32 + pad.h as f32 * (1.0 - frac);
        scene.fill(pad.x as f32, y - stroke * 0.5, pad.w as f32, stroke, color);
    }

    if note_program {
        let scale = jambox_core::kaoss_scale(model.kaoss_scale_index as usize);
        let notes = jambox_core::scale_notes(
            scale.degrees,
            model.kaoss_key,
            kaoss_ui::clamp_root_midi(model.kaoss_root_midi),
            model.kaoss_octaves,
        );
        let n = notes
            .iter()
            .rposition(|&n| n != 0)
            .map(|i| i + 1)
            .unwrap_or(1)
            .max(1);
        let key = model.kaoss_key % 12;
        // Equal-width note cell edges (N notes → N+1 lines), roots brighter.
        for i in 0..=n {
            let frac = i as f32 / n as f32;
            let x = pad.x as f32 + pad.w as f32 * frac;
            let octave = i < n && (notes[i] % 12) == key;
            let (color, stroke) = if octave {
                (0xfb4934_u32, octave_w)
            } else {
                (0x4a2040_u32, regular)
            };
            scene.fill(x - stroke * 0.5, pad.y as f32, stroke, pad.h as f32, color);
        }
    } else {
        // FX programs: same 25/50/75% vertical guides as the Y axis.
        for &frac in &[0.25_f32, 0.50, 0.75] {
            let stroke = if (frac - 0.5).abs() < 0.001 {
                octave_w
            } else {
                regular
            };
            let x = pad.x as f32 + pad.w as f32 * frac;
            scene.fill(
                x - stroke * 0.5,
                pad.y as f32,
                stroke,
                pad.h as f32,
                0x3a1528,
            );
        }
    }
}
pub(crate) fn draw_kaoss_note_readout(scene: &mut Scene, pad: crate::layout::Rect, model: &NativeModel) {
    let Some(fx) = model.kaoss_sounding_x() else {
        return;
    };
    let label = kaoss_ui::midi_note_label(model.kaoss_note_at(fx));
    // Top-right of the overlay pad: clear of Y-axis labels (left) and strip.
    let w = 104;
    let h = 40;
    let r = Rect {
        x: pad.x + pad.w - w - 8,
        y: pad.y + 8,
        w,
        h,
    };
    scene.fill_rect(r, 0x1d2021);
    scene.text_centered(r, &label, 0xfbf1c7, 3);
}
pub(crate) fn draw_pad_name(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let index = model.pads_selected.min(15);
    scene.fill_rect(layout.content, 0x111111);
    scene.text(
        24,
        HUD_H + 8,
        &format!("NAME {}", phrases::pad_label(index)),
        0xfbf1c7,
    );
    let entry = layout.fm_name_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.pad_name_buf.is_empty() {
        "_"
    } else {
        model.pad_name_buf.as_str()
    };
    scene.text(entry.x + 12, entry.y + 16, shown, 0xfbf1c7);
    for key_index in 0..crate::layout::fm_name_key_count() {
        let key = layout.fm_name_key(key_index);
        let label = crate::layout::fm_name_key_label(key_index);
        let color = if label == "DEL" { 0x9d0006 } else { 0x3c3836 };
        scene.fill_rect(key, color);
        scene.text_centered(key, label, 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.fm_name_ok(), 0x689d6a);
    scene.text_centered(layout.fm_name_ok(), "OK", 0x1d2021, 2);
    scene.fill_rect(layout.fm_name_cancel(), 0x504945);
    scene.text_centered(layout.fm_name_cancel(), "CANCEL", 0xfbf1c7, 2);
}
