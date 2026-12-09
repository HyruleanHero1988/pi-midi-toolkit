use super::*;
use super::helpers::*;

pub(crate) fn draw_drums(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    if model.kit_edit_open {
        drums::draw_kit_edit(scene, model);
        return;
    }
    if model.kit_repeat_open {
        drums::draw_kit_repeat(scene, model);
        return;
    }

    scene.text(24, HUD_H + 8, "DRUM KIT", 0xfbf1c7);

    let sel_cell = phrases::PHRASE_GRID_CELLS[model.kit_selected];
    let sel_note = model.controller_profile.note_for_phrase_cell(sel_cell);
    let model_name = drum_model_for_note(sel_note).name().replace('_', " ");
    let macros = model.edit_drum_macros();
    let target = if model.kit_all_drums {
        "ALL DRUMS".to_string()
    } else {
        format!("{} {}", phrases::pad_label(sel_cell), model_name)
    };
    let status = format!(
        "{}  T{:.0} S{:.0} P{:.0} D{:.0} L{:.0}",
        target,
        macros[0] * 100.0,
        macros[1] * 100.0,
        macros[2] * 100.0,
        macros[3] * 100.0,
        macros[4] * 100.0,
    );
    scene.text_centered(
        Rect {
            x: 160,
            y: HUD_H + 6,
            w: 480,
            h: 24,
        },
        &status,
        0xfabd2f,
        2,
    );

    for screen_index in 0..16 {
        let cell = layout.kit_pad_cell(screen_index);
        let phrase_cell = phrases::PHRASE_GRID_CELLS[screen_index];
        let note = model.controller_profile.note_for_phrase_cell(phrase_cell);
        let voice = drum_model_for_note(note).name().replace('_', " ");
        let repeat = model.drum_repeat_for_note(note);
        let selected = !model.kit_all_drums && screen_index == model.kit_selected;
        let bg = if selected {
            0xd79921
        } else if repeat.is_on() {
            0x365a5c
        } else {
            0x3c3836
        };
        scene.fill_rect(cell, bg);
        scene.text_centered(
            Rect {
                x: cell.x,
                y: cell.y + 4,
                w: cell.w,
                h: 18,
            },
            &phrases::pad_label(phrase_cell),
            0xfbf1c7,
            2,
        );
        scene.text_centered(
            Rect {
                x: cell.x + 2,
                y: cell.y + cell.h / 2 - 2,
                w: cell.w - 4,
                h: 18,
            },
            &voice,
            0xa89984,
            1,
        );
        if let Some(label) = repeat.pad_label() {
            scene.text_centered(
                Rect {
                    x: cell.x + 2,
                    y: cell.y + cell.h - 20,
                    w: cell.w - 4,
                    h: 16,
                },
                label,
                if selected { 0xfbf1c7 } else { 0x83c07c },
                1,
            );
        }
    }

    let repeat_bg = if model.edit_drum_repeat().is_on() && !model.edit_drum_repeat_mixed() {
        0x458588
    } else if model.edit_drum_repeat_mixed() {
        0xb16286
    } else {
        0x504945
    };
    scene.fill_rect(layout.kit_note_repeat, repeat_bg);
    scene.text_centered(
        layout.kit_note_repeat,
        &model.note_repeat_button_label(),
        0xfbf1c7,
        2,
    );
    scene.fill_rect(
        layout.kit_repeat_lock,
        if model.drum_repeat_lock {
            0xd79921
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.kit_repeat_lock,
        if model.drum_repeat_lock {
            "LOCK"
        } else {
            "HOLD"
        },
        if model.drum_repeat_lock {
            0x1d2021
        } else {
            0xfbf1c7
        },
        2,
    );

    scene.fill_rect(layout.kit_wave, 0x689d6a);
    scene.text_centered(layout.kit_wave, "WAVE", 0xfbf1c7, 2);

    let all_bg = if model.kit_all_drums {
        0xb16286
    } else {
        0x504945
    };
    scene.fill_rect(layout.kit_all, all_bg);
    scene.text_centered(layout.kit_all, "ALL DRUMS", 0xfbf1c7, 2);
}
pub(crate) fn draw_kit_edit(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let macros = model.edit_drum_macros();
    let title = if model.kit_all_drums {
        "ALL DRUMS".to_string()
    } else {
        let cell = phrases::PHRASE_GRID_CELLS[model.kit_selected];
        format!(
            "{} {}",
            phrases::pad_label(cell),
            model.selected_drum_model().name().replace('_', " ")
        )
    };
    scene.text(24, HUD_H + 8, "DRUM WAVE", 0xfbf1c7);
    scene.text_centered(
        Rect {
            x: 160,
            y: HUD_H + 6,
            w: 480,
            h: 24,
        },
        &title,
        0xfabd2f,
        2,
    );

    helpers::draw_scope_wave(scene, layout.kit_edit_scope(), &model.kit_wave);

    const LABELS: [&str; 5] = ["TONE", "SNAP", "PITCH", "DECAY", "LEVEL"];
    for index in 0..5 {
        helpers::draw_column_slider(
            scene,
            layout.kit_edit_slider(index),
            LABELS[index],
            macros[index],
            0x689d6a,
            2,
        );
    }

    scene.fill_rect(layout.kit_edit_play(), 0x458588);
    scene.text_centered(layout.kit_edit_play(), "PLAY", 0xffffff, 2);
    scene.text(
        layout.kit_edit_play().x + 256,
        layout.kit_edit_play().y + 18,
        "BACK returns to pads",
        0xa89984,
    );
}
pub(crate) fn draw_kit_repeat(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let title = if model.kit_all_drums {
        "ALL DRUMS".to_string()
    } else {
        let cell = phrases::PHRASE_GRID_CELLS[model.kit_selected];
        format!(
            "{} {}",
            phrases::pad_label(cell),
            model.selected_drum_model().name().replace('_', " ")
        )
    };
    scene.text(24, HUD_H + 8, "NOTE REPEAT", 0xfbf1c7);
    scene.text_centered(
        Rect {
            x: 200,
            y: HUD_H + 6,
            w: 440,
            h: 24,
        },
        &title,
        0xfabd2f,
        2,
    );

    let current = model.edit_drum_repeat();
    let mixed = model.edit_drum_repeat_mixed();
    for (index, choice) in RepeatDivisionChoice::ALL.iter().enumerate() {
        let cell = layout.kit_repeat_choice_cell(index);
        let active = !mixed && *choice == current;
        scene.fill_rect(cell, if active { 0x458588 } else { 0x3c3836 });
        scene.text_centered(cell, choice.label(), 0xffffff, 2);
    }

    scene.fill_rect(
        layout.kit_repeat_lock_row(),
        if model.drum_repeat_lock {
            0xd79921
        } else {
            0x3c3836
        },
    );
    scene.text_centered(
        layout.kit_repeat_lock_row(),
        if model.drum_repeat_lock {
            "LOCK ON — tap a pad to start/stop on the grid"
        } else {
            "HOLD — keep a pad down to repeat · LOCK latches it"
        },
        if model.drum_repeat_lock {
            0x1d2021
        } else {
            0xfbf1c7
        },
        2,
    );
}
