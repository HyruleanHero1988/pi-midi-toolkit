use super::*;
use super::helpers::*;

pub(crate) fn draw_chords(scene: &mut Scene, model: &NativeModel) {
    use crate::chords::{self, Overlay, QualityRow, KEY_NAMES, PALETTE_SLOTS, ROOT_NAMES};

    let layout = model.layout;
    if let Some(overlay) = model.chords_overlay {
        let title = match overlay {
            Overlay::Key => "KEY",
            Overlay::Changes => "PROGRESSIONS",
        };
        scene.text_scaled(
            layout.content.x + 12,
            layout.content.y + 14,
            title,
            0xfbf1c7,
            3,
        );
        scene.button(layout.chords_overlay_close(), 0x9d0006);
        scene.text_centered(layout.chords_overlay_close(), "CLOSE", 0xfbf1c7, 2);
        match overlay {
            Overlay::Key => {
                for pc in 0..12u8 {
                    let cell = layout.chords_overlay_cell(pc as usize, 12);
                    let on = model.chords_key == pc;
                    scene.button(cell, if on { 0xcc241d } else { 0x3c3836 });
                    scene.text_centered(cell, KEY_NAMES[pc as usize], 0xfbf1c7, 2);
                }
            }
            Overlay::Changes => {
                let n = chords::PROGRESSIONS.len();
                for (i, prog) in chords::PROGRESSIONS.iter().enumerate() {
                    let cell = layout.chords_overlay_cell(i, n);
                    scene.button(cell, 0x504945);
                    scene.text(cell.x + 8, cell.y + 10, prog.name, 0xfbf1c7);
                    scene.text(cell.x + 8, cell.y + 32, prog.label, 0xa89984);
                }
            }
        }
        return;
    }

    let tools = [
        model.chords_out.short_label(),
        if model.chords_hold { "HOLD" } else { "MOM" },
        KEY_NAMES[model.chords_key as usize],
        "PROGS",
        if model.chords_arm { "ARM*" } else { "ARM" },
    ];
    let tool_colors = [
        model.chords_out.color(),
        if model.chords_hold {
            0xb16286
        } else {
            0x3c3836
        },
        0x458588,
        0xd79921,
        if model.chords_arm { 0xcc241d } else { 0x3c3836 },
    ];
    for i in 0..5 {
        let cell = layout.chords_tool(i);
        scene.button(cell, tool_colors[i]);
        scene.text_centered(cell, tools[i], 0xfbf1c7, 2);
    }

    scene.fill_rect(layout.chords_root_strip, 0x111111);
    for col in 0..12 {
        let label = layout.chords_root_label(col);
        scene.text_centered(label, ROOT_NAMES[col], 0xa89984, 1);
    }
    let held = model.chords_held_buttons();
    for row in 0..3 {
        let qrow = QualityRow::from_index(row).unwrap();
        for col in 0..12 {
            let cell = layout.chords_button(col, row);
            let lit = if !held.is_empty() {
                held.iter().any(|&(c, r)| c == col && r == qrow)
            } else {
                model
                    .chords_current
                    .map(|spec| {
                        chords::lit_buttons_for_chord(spec)
                            .iter()
                            .any(|&(c, r)| c == col && r == qrow)
                    })
                    .unwrap_or(false)
            };
            let color = match (qrow, lit) {
                (QualityRow::Maj, true) => 0xcc241d,
                (QualityRow::Maj, false) => 0x9d0006,
                (QualityRow::Min, true) => 0x458588,
                (QualityRow::Min, false) => 0x076678,
                (QualityRow::Seven, true) => 0xd79921,
                (QualityRow::Seven, false) => 0xb57614,
            };
            scene.button(cell, color);
            scene.text_centered(cell, qrow.label(), 0xfbf1c7, 1);
        }
    }

    scene.fill_rect(layout.chords_strum, 0x1d2021);
    scene.button(layout.chords_oct_down(), 0x504945);
    scene.text_centered(layout.chords_oct_down(), "OCT-", 0xffffff, 1);
    scene.button(layout.chords_oct_up(), 0x504945);
    scene.text_centered(layout.chords_oct_up(), "OCT+", 0xffffff, 1);
    let oct_label = {
        let midi = chords::block_base_for_octave(model.chords_octave);
        let octave = (midi as i32 / 12) - 1;
        format!("C{octave}")
    };
    scene.text_centered(layout.chords_oct_label(), &oct_label, 0xfbf1c7, 2);
    let play = layout.chords_strum_play();
    if let Some(spec) = model.chords_current {
        scene.text(play.x + 8, play.y + 2, &spec.name(), 0xfe8019);
    }
    let spec_root = model.chords_current.map(|spec| spec.root);
    let strum_notes = model
        .chords_current
        .map(|spec| spec.strum_strings_at(chords::strum_base_for_octave(model.chords_octave)));
    let n = strum_notes
        .as_ref()
        .map(|plate| plate.len())
        .unwrap_or(8)
        .max(1);
    let left = play.x + chords::STRUM_BAND_LEFT_INSET;
    let right = play.x + play.w - chords::STRUM_BAND_RIGHT_INSET;
    let span = (right - left).max(1);
    for i in 0..n {
        let x = if n == 1 {
            left
        } else {
            left + (i as i32 * span) / (n as i32 - 1)
        };
        scene.fill_rect(
            Rect {
                x,
                y: play.y + 16,
                w: 3,
                h: play.h - 32,
            },
            {
                let is_root = strum_notes
                    .as_ref()
                    .zip(spec_root)
                    .map(|(plate, root)| plate.as_slice()[i] % 12 == root)
                    .unwrap_or(i % 3 == 0);
                if is_root {
                    0xebdbb2
                } else {
                    0x504945
                }
            },
        );
        if let Some(ref plate) = strum_notes {
            let label = crate::kaoss_ui::midi_note_label(plate.as_slice()[i]);
            scene.text_scaled(x - 4, play.y + play.h - 14, &label, 0xa89984, 1);
        }
    }

    scene.text(
        layout.chords_palette.x + 4,
        layout.chords_palette.y + 2,
        "PALETTE",
        0xa89984,
    );
    for slot in 0..PALETTE_SLOTS {
        let cell = layout.chords_palette_slot(slot);
        match model.chords_palette[slot] {
            Some(spec) => {
                let on = model.chords_current == Some(spec);
                scene.button(cell, if on { 0xcc241d } else { 0x689d6a });
                scene.text_centered(cell, &spec.name(), 0xfbf1c7, 1);
            }
            None => {
                scene.button(cell, 0x3c3836);
                scene.text_centered(cell, "+", 0x665c54, 2);
            }
        }
    }
}
