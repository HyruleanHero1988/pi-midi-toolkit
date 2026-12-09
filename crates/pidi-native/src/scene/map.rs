use super::*;
use super::helpers::*;

pub(crate) fn draw_map_port_rows(
    scene: &mut Scene,
    names: &[String],
    filter: &str,
    connected: &str,
    row: impl Fn(usize) -> crate::layout::Rect,
) {
    let filter_lc = filter.trim().to_ascii_lowercase();
    for (index, name) in names
        .iter()
        .take(crate::layout::Layout::MAP_PORT_ROWS)
        .enumerate()
    {
        let rect = row(index);
        let name_lc = name.to_ascii_lowercase();
        let selected = if filter_lc.is_empty() {
            !midi_core::is_virtual_port_name(name)
        } else {
            name_lc.contains(&filter_lc)
        };
        let live = map_port_is_live(connected, name);
        let color = if live {
            0x689d6a
        } else if selected {
            0x458588
        } else if midi_core::is_virtual_port_name(name) {
            0x3c3836
        } else {
            0x504945
        };
        scene.fill_rect(rect, color);
        scene.text_cell(
            Rect {
                x: rect.x + 4,
                y: rect.y + 4,
                w: rect.w - 8,
                h: rect.h - 8,
            },
            midi_core::short_port_label(name),
            0xffffff,
            2,
            TextAlign::Left,
        );
    }
}
pub(crate) fn draw_map(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    if let Some(input) = model.map_out_edit {
        scene.fill_rect(layout.map_channel_done(), 0x689d6a);
        scene.text_centered(layout.map_channel_done(), "DONE", 0xffffff, 2);
        scene.fill_rect(layout.map_channel_clear(), 0x9d0006);
        scene.text_centered(layout.map_channel_clear(), "CLEAR", 0xffffff, 2);
        scene.text(
            336,
            crate::layout::HUD_H + 16,
            &format!("CH {} → tap outputs", input + 1),
            0xfbf1c7,
        );
        let selected = midi_core::fanout_dest_mask(model.channel_map_bits[input as usize], input);
        for index in 0..16u8 {
            let rect = layout.map_channel_cell(index as usize);
            let on = selected & (1 << index) != 0;
            scene.button(rect, if on { 0x458588 } else { 0x3c3836 });
            scene.text_centered(rect, &format!("{}", index + 1), 0xfbf1c7, 3);
        }
        return;
    }

    scene.text(
        layout.content.x + 16,
        layout.content.y + 10,
        "MAP",
        0xfbf1c7,
    );
    scene.text(
        layout.content.x + 80,
        layout.content.y + 12,
        "tap in  ·  pick outs",
        0x83a598,
    );
    for index in 0..16u8 {
        let rect = layout.map_channel_cell(index as usize);
        let bits = model.channel_map_bits[index as usize];
        let targets = midi_core::format_fanout_targets(bits, index);
        let mapped = targets.is_some();
        scene.button(rect, if mapped { 0x458588 } else { 0x3c3836 });
        if let Some(targets) = targets {
            let top = crate::layout::Rect {
                x: rect.x,
                y: rect.y + 6,
                w: rect.w,
                h: rect.h / 2,
            };
            let bot = crate::layout::Rect {
                x: rect.x + 4,
                y: rect.y + rect.h / 2 - 2,
                w: rect.w - 8,
                h: rect.h / 2 - 6,
            };
            scene.text_centered(top, &format!("{}", index + 1), 0xfbf1c7, 3);
            scene.text_centered(bot, &targets, 0xfabd2f, 2);
        } else {
            scene.text_centered(rect, &format!("{}", index + 1), 0xfbf1c7, 3);
        }
    }
}
pub(crate) fn draw_ports(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let c = layout.content;
    scene.text(c.x + 16, c.y + 8, "PORTS / MIDI", 0xfbf1c7);
    scene.text_cell(
        Rect {
            x: c.x + 16,
            y: c.y + 32,
            w: c.w - 32,
            h: 16,
        },
        "Plug any class-compliant USB MIDI device. IN ALL = every keyboard.",
        0x83a598,
        2,
        TextAlign::Left,
    );
    let activity = if model.last_midi_activity.is_empty() {
        if model.midi_in_connected.is_empty() {
            "play a key — waiting for USB MIDI in".to_string()
        } else {
            format!(
                "listening on {}",
                midi_core::short_port_label(&model.midi_in_connected)
            )
        }
    } else {
        model.last_midi_activity.clone()
    };
    scene.text_cell(
        Rect {
            x: c.x + 16,
            y: c.y + 52,
            w: c.w - 32,
            h: 16,
        },
        &activity,
        0xfabd2f,
        2,
        TextAlign::Left,
    );

    scene.fill_rect(
        layout.map_in,
        if model.midi_in_connected.is_empty() {
            0x504945
        } else {
            0x689d6a
        },
    );
    scene.text_centered(
        layout.map_in,
        &map_port_button_label(&model.midi_in_filter, &model.midi_in_connected, "IN"),
        0xffffff,
        2,
    );
    scene.fill_rect(
        layout.map_out,
        if model.midi_out_connected.is_empty() {
            0x504945
        } else {
            0x458588
        },
    );
    scene.text_centered(
        layout.map_out,
        &map_port_button_label(&model.midi_out_filter, &model.midi_out_connected, "OUT"),
        0xffffff,
        2,
    );
    scene.fill_rect(layout.map_test, 0xd79921);
    scene.text_centered(layout.map_test, "TEST OUT", 0x1d2021, 2);

    scene.text(c.x + 16, crate::layout::HUD_H + 170, "INPUTS", 0xa0a0b8);
    scene.text(c.x + 408, crate::layout::HUD_H + 170, "OUTPUTS", 0xa0a0b8);
    map::draw_map_port_rows(
        scene,
        &model.midi_inputs,
        &model.midi_in_filter,
        &model.midi_in_connected,
        |i| layout.map_in_row(i),
    );
    map::draw_map_port_rows(
        scene,
        &model.midi_outputs,
        &model.midi_out_filter,
        &model.midi_out_connected,
        |i| layout.map_out_row(i),
    );

    scene.fill_rect(layout.map_thru_on, 0x689d6a);
    scene.text_centered(
        layout.map_thru_on,
        if model.host_busy() == Some(crate::host::HostTask::MapThruOn) {
            "WAIT"
        } else {
            "THRU ON"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(layout.map_thru_off, 0x9d0006);
    scene.text_centered(
        layout.map_thru_off,
        if model.host_busy() == Some(crate::host::HostTask::MapThruOff) {
            "WAIT"
        } else {
            "THRU OFF"
        },
        0xffffff,
        2,
    );
    scene.fill_rect(layout.map_refresh, 0x458588);
    scene.text_centered(
        layout.map_refresh,
        if model.host_busy() == Some(crate::host::HostTask::MapList) {
            "WAIT"
        } else {
            "REFRESH"
        },
        0xffffff,
        2,
    );
}
