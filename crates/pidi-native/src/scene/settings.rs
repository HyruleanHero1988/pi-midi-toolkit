use super::*;
use super::helpers::*;

pub(crate) fn draw_settings(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.text_scaled(
        layout.content.x + 12,
        layout.content.y + 8,
        "SETTINGS",
        0xfbf1c7,
        2,
    );
    scene.fill_rect(layout.settings_panic, 0x9d0006);
    scene.text_centered(layout.settings_panic, "PANIC", 0xffffff, 2);
    scene.fill_rect(layout.settings_all_off, 0x504945);
    scene.text_centered(layout.settings_all_off, "NOTES OFF", 0xffffff, 2);
    scene.fill_rect(layout.settings_audio, 0x458588);
    scene.text_centered(
        layout.settings_audio,
        &model.audio_out_button_label(),
        0xffffff,
        2,
    );
    scene.fill_rect(layout.settings_audio_in, 0x689d6a);
    scene.text_centered(
        layout.settings_audio_in,
        &model.audio_in_button_label(),
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_midi,
        0x83a598,
    );
    scene.text_centered(layout.settings_midi, "MIDI", 0xffffff, 2);
    scene.fill_rect(
        layout.settings_full_vel,
        if model.full_vel { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(
        layout.settings_full_vel,
        if model.full_vel {
            "FULL VEL: ON"
        } else {
            "FULL VEL: OFF"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_scale,
        if model.scale_lock != 0 { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(layout.settings_scale, &model.scale_lock_label(), 0xffffff, 2);
    scene.fill_rect(layout.settings_kaoss_y_bend, 0x504945);
    scene.text_centered(layout.settings_kaoss_y_bend, &model.kaoss_y_bend_label(), 0xffffff, 2);
    scene.fill_rect(layout.settings_kaoss_y_vel, 0x504945);
    scene.text_centered(layout.settings_kaoss_y_vel, &model.kaoss_y_vel_label(), 0xffffff, 2);
    scene.fill_rect(layout.settings_log, 0x504945);
    scene.text_centered(layout.settings_log, "LOG", 0xffffff, 2);
    scene.fill_rect(layout.settings_map, 0x83a598);
    scene.text_centered(layout.settings_map, "PORTS", 0xffffff, 2);
    scene.fill_rect(
        layout.settings_probe,
        if model.probe { 0x689d6a } else { 0x504945 },
    );
    scene.text_centered(
        layout.settings_probe,
        if model.probe { "PROBE ON" } else { "PROBE" },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_power_warn,
        if model.power_warn { 0xd79921 } else { 0x504945 },
    );
    scene.text_centered(
        layout.settings_power_warn,
        if model.power_warn { "PWR ON" } else { "PWR" },
        if model.power_warn { 0x1d2021 } else { 0xffffff },
        2,
    );
    let wifi_busy = model.host_busy() == Some(crate::host::HostTask::Wifi);
    scene.fill_rect(
        layout.settings_wifi,
        if wifi_busy { 0x504945 } else { 0xd79921 },
    );
    scene.text_centered(
        layout.settings_wifi,
        if wifi_busy { "WAIT" } else { "WIFI" },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_wifi_usb,
        if model.wifi_usb_hold {
            0x689d6a
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.settings_wifi_usb,
        if model.wifi_usb_hold { "NET ON" } else { "NET" },
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.settings_font,
        model.font_style.resolved().settings_color(),
    );
    scene.text_centered(
        layout.settings_font,
        &format!("FONT {}", model.font_style.label()),
        0xffffff,
        2,
    );
    let upd_busy = model.host_busy() == Some(crate::host::HostTask::UpdateCheck);
    scene.fill_rect(
        layout.settings_update,
        if upd_busy { 0x504945 } else { 0x689d6a },
    );
    scene.text_centered(
        layout.settings_update,
        if upd_busy { "WAIT" } else { "UPDATE" },
        0xffffff,
        2,
    );
    // WIFI / UPDATE / MAP write status_line — show it here (chrome truncates >12 chars).
    if !model.status_line.is_empty() && !model.update_panel_open && !model.wifi_panel_open {
        let y = layout.settings_map.y + layout.settings_map.h + 4;
        scene.text(layout.content.x + 16, y, &model.status_line, 0xfabd2f);
    }
}
