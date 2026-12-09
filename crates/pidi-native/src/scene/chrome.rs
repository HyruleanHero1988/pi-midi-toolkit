use super::*;
use super::helpers::chrome_status;

pub(crate) fn draw_power_menu(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "POWER",
        0xfbf1c7,
        3,
    );
    let blank_label = screensaver::timeout_label_dynamic(model.screensaver.timeout_sec);
    scene.button(layout.power_blank_cycle, 0x3c3836);
    scene.text_centered(layout.power_blank_cycle, &blank_label, 0xffffff, 2);
    scene.text(
        layout.content.x + 12,
        layout.content.y + 36,
        "Unplug only after shut down.",
        0xa89984,
    );
    scene.button(layout.power_shutdown, 0x9d0006);
    scene.text_centered(layout.power_shutdown, "SHUT DOWN", 0xfbf1c7, 3);
    scene.button(layout.power_reboot, 0xd79921);
    scene.text_centered(layout.power_reboot, "REBOOT", 0x1d2021, 3);
    scene.button(layout.power_screen_off, 0x1d2021);
    scene.text_centered(layout.power_screen_off, "SCREEN OFF", 0xfbf1c7, 2);
}
pub(crate) fn draw_midi_panel(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "MIDI",
        0xfbf1c7,
        3,
    );
    scene.button(layout.midi_close(), 0x504945);
    scene.text_centered(layout.midi_close(), "CLOSE", 0xffffff, 2);
    scene.text(
        layout.content.x + 16,
        layout.content.y + 48,
        "Tap a control, then a destination. RANGE sets the travel.",
        0xa89984,
    );
    for (i, source) in midi_core::MidiSource::ALL.iter().enumerate() {
        let row = layout.midi_source_row(i);
        let dest = model.midi_dest_for(i);
        let selected = model.midi_assign_pick == i;
        scene.button(row, if selected { 0x458588 } else { 0x3c3836 });
        scene.text(row.x + 12, row.y + 16, source.label(), 0xfbf1c7);
        let range_cell = layout.midi_range_cell(i);
        if range_cell.w > 0 {
            let range = model.midi_range_for(i);
            let bipolar = range == midi_core::StickRange::Bipolar;
            scene.button(range_cell, if bipolar { 0x076678 } else { 0x79740e });
            scene.text_centered(range_cell, range.label(), 0xffffff, 2);
        }
        scene.text_centered(
            Rect {
                x: row.x + row.w - 200,
                y: row.y,
                w: 188,
                h: row.h,
            },
            dest.label(),
            if selected { 0xfabd2f } else { 0xebdbb2 },
            2,
        );
    }
    for (i, dest) in midi_core::MidiDest::ALL.iter().enumerate() {
        let cell = layout.midi_dest_cell(i);
        let current = model.midi_dest_for(model.midi_assign_pick);
        scene.button(cell, if *dest == current { 0x689d6a } else { 0x3c3836 });
        scene.text_centered(cell, dest.label(), 0xffffff, 2);
    }
}
pub(crate) fn draw_update_panel(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "UPDATE",
        0xfbf1c7,
        3,
    );
    scene.button(layout.update_close, 0x504945);
    scene.text_centered(layout.update_close, "CLOSE", 0xffffff, 2);

    // Status body — wrap by drawing lines.
    let mut y = layout.content.y + 72;
    let status_bottom = layout.update_check.y - 6;
    for line in model.update_status.lines().take(12) {
        if y + 16 > status_bottom {
            break;
        }
        let color = if line.contains("available")
            || line.contains("UPDATE available")
            || line.contains("Reloading")
        {
            0xb8bb26
        } else if line.contains("stale") || line.contains("INSTALL failed") {
            0xfb4934
        } else if line.starts_with("Running:") {
            0xfabd2f
        } else {
            0xebdbb2
        };
        scene.text(layout.content.x + 16, y, line, color);
        y += 22;
    }

    let check_label = if model.update_confirming {
        "CANCEL"
    } else if model.update_busy {
        "…"
    } else {
        "CHECK"
    };
    let check_bg = if model.update_confirming {
        0x504945
    } else if model.update_busy {
        0x3c3836
    } else {
        0x458588
    };
    scene.button(layout.update_check, check_bg);
    scene.text_centered(layout.update_check, check_label, 0xffffff, 2);

    let (apply_label, apply_bg) = if model.update_busy {
        ("…", 0x3c3836)
    } else if model.update_confirming {
        ("INSTALL NOW", 0x9d0006)
    } else if model.update_available {
        ("UPDATE", 0x689d6a)
    } else {
        ("UPDATE", 0x3c3836)
    };
    scene.button(layout.update_apply, apply_bg);
    scene.text_centered(layout.update_apply, apply_label, 0xffffff, 2);
}
pub(crate) fn draw_wifi_panel(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 12,
        "WIFI",
        0xfbf1c7,
        3,
    );
    scene.button(layout.wifi_close(), 0x504945);
    scene.text_centered(layout.wifi_close(), "CLOSE", 0xffffff, 2);

    scene.text(
        layout.content.x + 16,
        layout.wifi_status_y(),
        &model.wifi_status,
        0xfabd2f,
    );

    for i in 0..crate::wifi::LIST_VISIBLE {
        let cell = layout.wifi_row(i);
        let idx = model.wifi_scroll + i;
        match model.wifi_networks.get(idx) {
            Some(net) => {
                let bg = if net.in_use { 0x458588 } else { 0x3c3836 };
                scene.button(cell, bg);
                let label = net.label();
                let short = if label.len() > 36 {
                    format!("{}…", &label[..35])
                } else {
                    label
                };
                scene.text(cell.x + 10, cell.y + 16, &short, 0xfbf1c7);
            }
            None => {
                scene.button(cell, 0x1d2021);
            }
        }
    }

    scene.button(layout.wifi_scroll_up(), 0x504945);
    scene.text_centered(layout.wifi_scroll_up(), "^", 0xffffff, 2);
    scene.button(layout.wifi_scroll_down(), 0x504945);
    scene.text_centered(layout.wifi_scroll_down(), "v", 0xffffff, 2);

    let scan_bg = if model.wifi_busy { 0x3c3836 } else { 0x458588 };
    let rejoin_bg = if model.wifi_busy { 0x3c3836 } else { 0xd79921 };
    scene.button(layout.wifi_scan_btn(), scan_bg);
    scene.text_centered(
        layout.wifi_scan_btn(),
        if model.wifi_busy { "…" } else { "SCAN" },
        0xffffff,
        2,
    );
    scene.button(layout.wifi_rejoin_btn(), rejoin_bg);
    scene.text_centered(
        layout.wifi_rejoin_btn(),
        if model.wifi_busy { "…" } else { "REJOIN" },
        0xffffff,
        2,
    );
}
pub(crate) fn draw_wifi_keyboard(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 10,
        "PASSWORD",
        0xfbf1c7,
        2,
    );
    let sub = if model.wifi_kb_ssid.len() > 28 {
        format!("{}…", &model.wifi_kb_ssid[..27])
    } else {
        model.wifi_kb_ssid.clone()
    };
    scene.text(
        layout.content.x + 200,
        layout.content.y + 14,
        &sub,
        0xa89984,
    );
    scene.button(layout.wifi_kb_cancel(), 0x9d0006);
    scene.text_centered(layout.wifi_kb_cancel(), "CANCEL", 0xffffff, 1);

    let entry = layout.wifi_kb_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.wifi_kb_show {
        model.wifi_kb_text.clone()
    } else {
        "*".repeat(model.wifi_kb_text.chars().count())
    };
    let shown = if shown.len() > 40 {
        format!("…{}", &shown[shown.len().saturating_sub(39)..])
    } else {
        shown
    };
    scene.text(entry.x + 8, entry.y + 12, &shown, 0xfbf1c7);
    scene.button(layout.wifi_kb_show(), 0x504945);
    scene.text_centered(
        layout.wifi_kb_show(),
        if model.wifi_kb_show { "HIDE" } else { "SHOW" },
        0xffffff,
        1,
    );

    let rows = if model.wifi_kb_sym {
        crate::wifi::keyboard_sym_rows()
    } else {
        crate::wifi::keyboard_abc_rows(model.wifi_kb_shift)
    };
    for (ri, row) in rows.iter().enumerate() {
        let mut col = 0i32;
        for (label, action, span) in row {
            if *action == "pad" {
                col += i32::from(*span);
                continue;
            }
            let cell = layout.wifi_kb_key(ri, col, *span);
            let bg = match *action {
                "ok" => 0x689d6a,
                "shift" if model.wifi_kb_shift => 0xd79921,
                "sym" | "abc" | "shift" | "back" => 0x504945,
                _ => 0x3c3836,
            };
            scene.button(cell, bg);
            scene.text_centered(cell, label, 0xffffff, 1);
            col += i32::from(*span);
        }
    }
}
pub(crate) fn draw_screensaver(scene: &mut Scene, model: &NativeModel) {
    scene.fill(0.0, 0.0, SCREEN_W as f32, SCREEN_H as f32, 0x000000);
    let hint = "TAP TO WAKE";
    let gw = (crate::font::GLYPH_W * 3) as f32;
    let gh = (crate::font::GLYPH_H * 3) as f32;
    let span_x = (SCREEN_W as f32 - gw * hint.len() as f32 - 32.0).max(0.0);
    let span_y = (SCREEN_H as f32 - gh - 32.0).max(0.0);
    let t = model.screensaver_orbit();
    let x = 16.0 + ((t * 2.0 * std::f32::consts::PI / 47.0).sin() * 0.5 + 0.5) * span_x;
    let y = 16.0 + ((t * 2.0 * std::f32::consts::PI / 31.0 + 1.2).sin() * 0.5 + 0.5) * span_y;
    scene.text_scaled(x as i32, y as i32, hint, 0x665c54, 3);
}
pub(crate) fn draw_chrome(scene: &mut Scene, model: &NativeModel) {
    use crate::layout::JAM_MODES;

    let layout = model.layout;
    // Tk top bar: warm charcoal, cyan brand, ← BACK / HOME / POWER, jam tabs.
    scene.fill_rect(layout.nav, 0x1d2021);
    scene.text_scaled(10, 16, crate::font::BRAND, 0x00d4ff, 3);

    let back = layout.nav_back();
    scene.button(
        back,
        if model.can_nav_back() {
            0x3c3836
        } else {
            0x1d2021
        },
    );
    scene.text_centered(back, "<", 0xfbf1c7, 2);

    let home = layout.nav_home();
    scene.button(
        home,
        if model.mode == UiMode::Home {
            0x458588
        } else {
            0x3c3836
        },
    );
    scene.text_centered(home, "HOME", 0xfbf1c7, 2);

    let power = layout.nav_power();
    scene.button(
        power,
        if model.power_menu_open {
            0xb16286
        } else {
            0x9d0006
        },
    );
    scene.text_centered(power, "POWER", 0xfbf1c7, 2);

    let rec = layout.nav_chrome_rec();
    let (rec_label, rec_bg) = model.seq.chrome_rec_label();
    scene.button(rec, rec_bg);
    scene.text_centered(rec, rec_label, 0xffffff, 2);

        for (i, mode) in JAM_MODES.iter().enumerate() {
        let cell = layout.nav_jam(i);
        // SeqGrid is a SEQ sub-page — keep the SEQ jam tab lit.
        let active = *mode == model.mode
            || (*mode == UiMode::Seq && model.mode == UiMode::SeqGrid);
        let recording_seq = *mode == UiMode::Seq && model.seq.is_recording();
        scene.button(
            cell,
            if active {
                0x458588
            } else if recording_seq {
                0x9d0006
            } else {
                0x3c3836
            },
        );
        scene.text_centered(cell, mode.label(), 0xfbf1c7, 2);
    }

    scene.fill_rect(layout.status_bar, 0x161616);
    helpers::draw_live_scope(scene, layout.status_bar, model, 0x3a4a28);
    let status = chrome_status(model);
    if !status.is_empty() {
        scene.text_centered(layout.status_bar, &status, 0xfe8019, 2);
    }
}
pub(crate) fn draw_power_warn(scene: &mut Scene, model: &NativeModel) {
    if !model.power_warn {
        return;
    }
    let Some(label) = model.throttle.badge_label() else {
        return;
    };
    let active = model.throttle.power_fault_now();
    let flash_on = !active || (model.frame / 20) % 2 == 0;
    let bolt = if active && flash_on {
        0xfabd2f
    } else if active {
        0xfb4934
    } else {
        0xd79921
    };
    let pill_bg = if active { 0x9d0006 } else { 0x3c3836 };
    let fg = if active && flash_on {
        0x1d2021
    } else {
        0xfbf1c7
    };

    // Overlay only — never grows HUD or shifts mode layout.
    let bar = model.layout.status_bar;
    let pill = crate::layout::Rect {
        x: bar.x + 4,
        y: bar.y + 3,
        w: 118,
        h: (bar.h - 6).max(12),
    };
    scene.fill_rect(pill, pill_bg);
    chrome::draw_lightning_bolt(scene, (pill.x + 4) as f32, (pill.y + 3) as f32, bolt);
    scene.text(pill.x + 20, pill.y + 2, label, fg);
}
pub(crate) fn draw_lightning_bolt(scene: &mut Scene, x: f32, y: f32, color: u32) {
    scene.fill(x + 5.0, y, 4.0, 2.0, color);
    scene.fill(x + 3.0, y + 2.0, 5.0, 2.0, color);
    scene.fill(x + 1.0, y + 4.0, 6.0, 2.0, color);
    scene.fill(x + 4.0, y + 6.0, 5.0, 2.0, color);
    scene.fill(x + 2.0, y + 8.0, 4.0, 3.0, color);
}
pub(crate) fn draw_settings_picker(scene: &mut Scene, model: &NativeModel, kind: crate::model::SettingsPicker) {
    let layout = model.layout;
    let c = layout.content;
    scene.fill_rect(c, 0x111111);
    let title = NativeModel::settings_picker_title(kind);
    let hint = NativeModel::settings_picker_hint(kind);
    scene.text(c.x + 8, c.y + 12, title, 0xfbf1c7);
    scene.text(c.x + 8, c.y + 32, hint, 0xa89984);
    let n = model.settings_picker_count(kind);
    let selected = model.settings_picker_selected(kind);
    let grid = layout.settings_picker_grid(n);
    for index in grid.visible_range(model.settings_picker_scroll) {
        let cell = grid.cell_rect(index, model.settings_picker_scroll);
        if cell.y + cell.h < grid.viewport.y || cell.y > grid.viewport.y + grid.viewport.h {
            continue;
        }
        let on = index == selected;
        scene.button(cell, if on { 0x458588 } else { 0x3c3836 });
        let label = model.settings_picker_label(kind, index);
        scene.text_centered(cell, &label, 0xffffff, 2);
    }
    let done = layout.settings_picker_done();
    scene.button(done, 0x458588);
    scene.text_centered(done, "DONE", 0xffffff, 2);
}
