use super::*;
use super::helpers::*;

pub(crate) fn draw_seq(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let seq = &model.seq;

    scene.text(16, HUD_H + 10, "Sequencer", 0xfbf1c7);
    let status = if seq.status.chars().count() > 38 {
        format!("{}…", seq.status.chars().take(38).collect::<String>())
    } else {
        seq.status.clone()
    };
    scene.text_scaled(16, HUD_H + 28, &status, 0xfabd2f, 1);
    let layer = clip_text(&seq.layer_line, 490, 1);
    scene.text_scaled(16, HUD_H + 42, &layer, 0x83a598, 1);

    let (rec_label, rec_bg) = seq.rec_label();
    let (play_label, play_bg) = seq.play_label();
    scene.fill_rect(layout.seq_rec, rec_bg);
    scene.text_centered(layout.seq_rec, rec_label, 0xffffff, 2);
    scene.fill_rect(layout.seq_play, play_bg);
    scene.text_centered(layout.seq_play, play_label, 0xffffff, 2);

    let pending = seq.has_pending();
    let keep_bg = if pending { 0x458588 } else { 0x3c3836 };
    let drop_bg = if pending { 0x665c54 } else { 0x3c3836 };
    let undo_bg = if seq.layer_count() > 1 {
        0x665c54
    } else {
        0x3c3836
    };
    scene.fill_rect(layout.seq_keep, keep_bg);
    scene.text_centered(layout.seq_keep, "KEEP", 0xffffff, 2);
    scene.fill_rect(layout.seq_drop, drop_bg);
    scene.text_centered(layout.seq_drop, "DROP", 0xffffff, 2);
    scene.fill_rect(layout.seq_undo, undo_bg);
    scene.text_centered(layout.seq_undo, "UNDO", 0xffffff, 2);

    let grid_offer = seq.backbone_grid_allowed();

    scene.fill_rect(layout.seq_len_double, 0x504945);
    scene.text_centered(layout.seq_len_double, "LEN x2", 0xffffff, 2);
    scene.fill_rect(layout.seq_len_halve, 0x504945);
    scene.text_centered(layout.seq_len_halve, "LEN /2", 0xffffff, 2);
    let extend_bg = if seq.extend_mode { 0x689d6a } else { 0x3c3836 };
    let extend_label = if seq.extend_mode { "EXTEND" } else { "WRAP" };
    scene.fill_rect(layout.seq_extend, extend_bg);
    scene.text_centered(layout.seq_extend, extend_label, 0xffffff, 2);
    let cue_bg = if seq.cue_beep { 0x689d6a } else { 0x3c3836 };
    scene.fill_rect(layout.seq_cue, cue_bg);
    scene.text_centered(layout.seq_cue, "BEEP", 0xffffff, 2);

    scene.fill_rect(layout.seq_stop, 0x504945);
    scene.text_centered(layout.seq_stop, "STOP", 0xffffff, 2);
    scene.fill_rect(layout.seq_clear, 0x3c3836);
    scene.text_centered(layout.seq_clear, "CLEAR", 0xffffff, 2);
    scene.fill_rect(
        layout.seq_to_pad,
        if model.seq_to_pad_armed {
            0xd79921
        } else {
            0x458588
        },
    );
    scene.text_centered(layout.seq_to_pad, ">PAD", 0xffffff, 2);
    scene.fill_rect(layout.seq_all_off, 0x665c54);
    scene.text_centered(layout.seq_all_off, "ALL OFF", 0xffffff, 2);
    scene.fill_rect(layout.seq_bpm_down, 0x282828);
    scene.text_centered(layout.seq_bpm_down, "- BPM", 0xffffff, 2);
    scene.fill_rect(layout.seq_bpm_up, 0x282828);
    scene.text_centered(layout.seq_bpm_up, "+ BPM", 0xffffff, 2);
    scene.fill_rect(layout.seq_qnt, model.clip_quantize.color());
    scene.text_centered(layout.seq_qnt, model.clip_quantize.label(), 0xffffff, 2);

    if grid_offer {
        scene.fill_rect(layout.seq_grid_mode, 0x458588);
        scene.text_centered(layout.seq_grid_mode, "GRID", 0xffffff, 2);
    }

    for (i, source) in crate::seq::SeqRecordSource::ALL.iter().enumerate() {
        let cell = layout.seq_rec_source_seg(i);
        let on = model.seq.record_source == *source;
        let bg = if on { source.color() } else { 0x3c3836 };
        scene.fill_rect(cell, bg);
        scene.text_centered(cell, source.label(), 0xffffff, 2);
    }

    if model.seq_to_pad_armed {
        scene.text_scaled(520, HUD_H + 42, "tap a PAD slot", 0xfabd2f, 1);
    } else if grid_offer {
        scene.text_scaled(340, HUD_H + 42, "GRID edits backbone drums", 0x83a598, 1);
    } else {
        scene.text_scaled(520, HUD_H + 42, ">PAD assigns loop", 0x83a598, 1);
    }

    scene.text(
        12,
        HUD_H + layout.content.h - 18,
        "REC locks loop · overdub · DRUMS|VOICE|BOTH filters capture",
        0x83a598,
    );
}
pub(crate) fn draw_seq_backbone_grid_page(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let page = layout.seq_backbone_grid_page();
    scene.fill_rect(page, 0x101010);

    scene.text(page.x + 10, page.y + 14, "BACKBONE GRID", 0xfabd2f);

    let exit = layout.seq_backbone_grid_exit();
    scene.fill_rect(exit, 0x689d6a);
    scene.text_centered(exit, "DONE → SEQ", 0xffffff, 2);

    let seq = &model.seq;
    let (play_label, play_bg) = seq.play_label();
    let transport = layout.seq_backbone_grid_transport();
    scene.fill_rect(transport, play_bg);
    scene.text_centered(transport, play_label, 0xffffff, 2);

    scene.text_scaled(
        page.x + 10,
        page.y + page.h - 14,
        "16 drums × 16 steps · PLAY/STOP · DONE or ← BACK returns to SEQ",
        0x665c54,
        1,
    );

    let grid = layout.seq_backbone_grid();
    let profile = &model.controller_profile;

    for step in 0..BACKBONE_GRID_STEPS {
        let cell = layout.seq_backbone_grid_cell(step, 0);
        if step % 4 == 0 {
            scene.text_scaled(
                cell.x + 1,
                grid.y + 1,
                &format!("{}", step + 1),
                0x665c54,
                1,
            );
        }
    }

    for row in 0..model.seq.backbone_grid_row_models().len() {
        let note = crate::seq::backbone_grid_midi_for_row(row, profile);
        let voice = drum_model_for_note(note);
        let row_top = layout.seq_backbone_grid_cell(0, row);
        let pad = phrases::pad_label(row);
        let label = format!("{} {}", pad, seq_drum_abbrev(voice));
        scene.text_scaled(
            grid.x + 2,
            row_top.y + (row_top.h / 2) - 4,
            &label,
            0x83a598,
            1,
        );
        for step in 0..BACKBONE_GRID_STEPS {
            let cell = layout.seq_backbone_grid_cell(step, row);
            let on = model
                .seq
                .backbone_grid_cell_on(step, row, profile);
            let beat = step % 4 == 0;
            let bg = if on {
                0x98971a
            } else if beat {
                0x2a2a28
            } else {
                0x1d2021
            };
            let draw = crate::layout::Rect {
                x: cell.x,
                y: cell.y,
                w: cell.w.saturating_sub(1).max(1),
                h: cell.h.saturating_sub(1).max(1),
            };
            scene.fill_rect(draw, bg);
            if on && draw.w > 3 && draw.h > 3 {
                scene.fill(
                    draw.x as f32 + 1.0,
                    draw.y as f32 + 1.0,
                    (draw.w - 2) as f32,
                    (draw.h - 2) as f32,
                    0xb8bb26,
                );
            }
        }
    }
}
