use super::*;
use super::helpers::*;

pub(crate) fn draw_pads(scene: &mut Scene, model: &NativeModel) {
    if model.pad_name_open {
        kaoss::draw_pad_name(scene, model);
        return;
    }

    let layout = model.layout;
    scene.fill_rect(layout.pads_qnt, model.clip_quantize.color());
    scene.text_centered(layout.pads_qnt, model.clip_quantize.label(), 0xffffff, 1);
    scene.fill_rect(
        layout.pads_play,
        if !model.pads_edit { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(layout.pads_play, "PLAY", 0xffffff, 2);
    scene.fill_rect(
        layout.pads_edit,
        if model.pads_edit { 0xd79921 } else { 0x3c3836 },
    );
    scene.text_centered(layout.pads_edit, "EDIT", 0xffffff, 2);

    if model.pads_edit {
        scene.fill_rect(
            layout.pads_clear,
            if model.pads_clear_armed {
                0xcc241d
            } else {
                0x9d0006
            },
        );
        scene.text_centered(
            layout.pads_clear,
            if model.pads_clear_armed {
                "CLR?"
            } else {
                "CLEAR"
            },
            0xffffff,
            2,
        );
        let trig = if model.phrases[model.pads_selected.min(15)].loop_mode {
            "LOOP"
        } else {
            "ONE"
        };
        scene.fill_rect(layout.pads_trig, 0x458588);
        scene.text_centered(layout.pads_trig, trig, 0xffffff, 2);
        scene.fill_rect(
            layout.pads_mode,
            if model.pads_mode_armed {
                0xd79921
            } else {
                0x504945
            },
        );
        scene.text_centered(layout.pads_mode, "MODE", 0xffffff, 2);
        let pad = &model.phrases[model.pads_selected.min(15)];
        let voice_bg = if pad.voice_locked { 0xb16286 } else { 0x689d6a };
        let voice_label = if pad.voice_locked { "LOCK" } else { "FLW" };
        scene.fill_rect(layout.pads_voice, voice_bg);
        scene.text_centered(layout.pads_voice, voice_label, 0xffffff, 2);
        let synth_bg = if pad.local_synth { 0xd65d0e } else { 0x504945 };
        let synth_label = if pad.local_synth { "SYN" } else { "MIDI" };
        scene.fill_rect(layout.pads_synth, synth_bg);
        scene.text_centered(layout.pads_synth, synth_label, 0xffffff, 2);
        let ch_label = if pad.out_channel < 0 {
            "CH*".to_string()
        } else {
            format!("CH{}", pad.out_channel + 1)
        };
        scene.fill_rect(layout.pads_channel, 0x504945);
        scene.text_centered(layout.pads_channel, &ch_label, 0xffffff, 2);
        scene.fill_rect(layout.pads_name, 0x458588);
        scene.text_centered(layout.pads_name, "NAME", 0xffffff, 2);
        let rec_on = model.pads_recording.is_some();
        scene.fill_rect(layout.pads_rec, if rec_on { 0xcc241d } else { 0x9d0006 });
        scene.text_centered(
            layout.pads_rec,
            if rec_on { "STOP" } else { "REC" },
            0xffffff,
            2,
        );
        scene.fill_rect(layout.pads_vol_down, 0x3c3836);
        scene.text_centered(layout.pads_vol_down, "V-", 0xffffff, 2);
        scene.fill_rect(layout.pads_vol_up, 0x3c3836);
        scene.text_centered(layout.pads_vol_up, "V+", 0xffffff, 2);
    }

    if model.seq_to_pad_armed {
        scene.text(140, HUD_H + 18, "PAD armed — tap a slot", 0xfabd2f);
    }

    if layout.pads_out.w > 0 {
        scene.fill_rect(layout.pads_out, model.pads_out.color());
        scene.text_centered(layout.pads_out, model.pads_out.short_label(), 0xffffff, 2);
    }

    scene.fill_rect(layout.stop_all, 0x3c3836);
    scene.text_centered(layout.stop_all, "STOP", 0xffffff, 2);

    for index in 0..16 {
        let cell = layout.phrase_cell(index);
        let pad = &model.phrases[index];
        let selected = model.pads_edit && index == model.pads_selected;
        let color = if model.phrase_playing[index] {
            0x689d6a
        } else if selected {
            0xd79921
        } else if pad.empty {
            0x3c3836
        } else if pad.loop_mode {
            0x458588
        } else {
            0x076678
        };
        scene.fill_rect(cell, color);
        let label = phrases::pad_label(index);
        scene.text_centered(
            Rect {
                x: cell.x,
                y: cell.y + 8,
                w: cell.w,
                h: 20,
            },
            &label,
            0xfbf1c7,
            2,
        );
        if !pad.empty {
            let sub = if !pad.name.is_empty() {
                pad.name.as_str()
            } else if pad.loop_mode {
                "LOOP"
            } else {
                "ONE"
            };
            scene.text_centered(
                Rect {
                    x: cell.x,
                    y: cell.y + 30,
                    w: cell.w,
                    h: 18,
                },
                sub,
                0xd5c4a1,
                1,
            );
        }
    }
}
