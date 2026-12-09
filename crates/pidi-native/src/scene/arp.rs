use super::*;
use super::helpers::*;

pub(crate) fn draw_arp(scene: &mut Scene, model: &NativeModel) {
    use jambox_core::ArpOrder;

    let layout = model.layout;
    let latched = model.status.arp_latched;
    let banner = layout.arp_banner();
    scene.fill_rect(banner, if latched { 0x689d6a } else { 0x3c3836 });
    let root = kaoss_ui::midi_note_label(if model.status.arp_root == 0 {
        60
    } else {
        model.status.arp_root
    });
    let banner_text = if latched {
        format!("LATCHED  {root}  PLAY TO MOVE")
    } else {
        format!("HOLD A CHORD  {root}")
    };
    scene.text_centered(banner, &banner_text, 0xfbf1c7, 2);

    for (i, order) in ArpOrder::ALL.iter().enumerate() {
        let cell = layout.arp_order(i);
        let on = model.arp.order == *order;
        scene.button(cell, if on { 0xd65d0e } else { 0x3c3836 });
        scene.text_centered(cell, order.label(), 0xfbf1c7, 1);
    }

    let oct_label = model.arp.octaves_label();
    let gate_label = model.arp.gate_label();
    // OVER (default): leave-with-latch does not reseed from keys/chords.
    // FEED: leave-with-latch keeps capture armed so outside notes still feed.
    let feed_label = if model.arp.feed_outside {
        "FEED"
    } else {
        "OVER"
    };
    let tools = [
        if model.arp.latch { "LATCH" } else { "HOLD" },
        feed_label,
        model.arp.division.label(),
        "OCT-",
        oct_label.as_str(),
        "OCT+",
        gate_label.as_str(),
        model.arp.out.short_label(),
    ];
    let tool_colors = [
        if model.arp.latch { 0xb16286 } else { 0x3c3836 },
        if model.arp.feed_outside {
            0xd65d0e
        } else {
            0x3c3836
        },
        0x458588,
        0x3c3836,
        0x504945,
        0x3c3836,
        0x458588,
        model.arp.out.color(),
    ];
    for i in 0..8 {
        let cell = layout.arp_tool(i);
        scene.button(cell, tool_colors[i]);
        scene.text_centered(cell, tools[i], 0xfbf1c7, 1);
    }

    let live_step = model.status.arp_step as usize;
    for i in 0..16 {
        let cell = layout.arp_step(i, 16);
        let live = (i as u8) < model.arp.len;
        let add_slot = i == model.arp.len as usize;
        let selected = live && i == model.arp.selected;
        let playing = model.status.arp_enabled && i == live_step;
        let bg = if playing {
            0xfe8019
        } else if selected {
            0xd65d0e
        } else if live {
            0x504945
        } else if add_slot {
            0x3c3836
        } else {
            0x1d2021
        };
        scene.button(cell, bg);
        if live {
            scene.text_centered(
                cell,
                &crate::arp::ArpUi::interval_label(model.arp.steps[i]),
                0xfbf1c7,
                2,
            );
        } else if add_slot {
            scene.text_centered(cell, "+", 0xa89984, 2);
        }
    }

    let edits: &[&str] = if layout.show_on_screen_keys {
        &["-", "+", "ADD", "DEL", "KEY-", "KEY+"]
    } else {
        &["-", "+", "ADD", "DEL"]
    };
    for (i, label) in edits.iter().enumerate() {
        let cell = layout.arp_edit(i);
        scene.button(cell, 0x3c3836);
        scene.text_centered(cell, label, 0xfbf1c7, 2);
    }

    if layout.show_on_screen_keys {
        const WHITE_NOTES: [u8; 7] = [60, 62, 64, 65, 67, 69, 71];
        for (i, note) in WHITE_NOTES.iter().enumerate() {
            let cell = layout.arp_keyboard_white_rect(i);
            let held = model.status.arp_root == model.transpose_synth_key(*note);
            scene.fill_rect(cell, if held { 0xd65d0e } else { 0xebdbb2 });
            let black_h = (cell.h * 58) / 100;
            scene.text_centered(
                Rect {
                    x: cell.x,
                    y: cell.y + black_h,
                    w: cell.w,
                    h: (cell.h - black_h).max(12),
                },
                kaoss_ui::midi_note_label(model.transpose_synth_key(*note)).as_str(),
                0x1d2021,
                1,
            );
        }
        for i in 0..5 {
            scene.fill_rect(layout.arp_keyboard_black_rect(i), 0x1d2021);
        }
    }
}
