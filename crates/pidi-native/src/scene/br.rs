use super::*;
use super::helpers::*;

pub(crate) fn draw_br(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    for i in 0..jambox_core::BR_PRESET_COUNT {
        let btn = layout.br_preset_button(i);
        let preset = jambox_core::BR_PRESETS[i];
        let on = model.br_preset == i;
        scene.fill_rect(btn, if on { 0x458588 } else { 0x504945 });
        scene.text_centered(btn, preset.label, 0xffffff, 2);
    }
    for i in 0..Layout::BR_PAGE_COUNT {
        let btn = layout.br_page_button(i);
        let on = model.br_page == i;
        scene.fill_rect(btn, if on { 0xb16286 } else { 0x3c3836 });
        scene.text_centered(btn, jambox_core::BR_PAGE_LABELS[i], 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);

    br::draw_br_scope(scene, model);

    let page = model.br_page % Layout::BR_PAGE_COUNT;
    let labels = jambox_core::BR_SLIDER_LABELS[page];
    for index in 0..Layout::BR_SLIDER_COUNT {
        let label = labels.get(index).copied().unwrap_or("");
        if label.is_empty() {
            continue;
        }
        let row = layout.br_slider(index);
        let value = model.br_slider_value(index);
        let needs_unison = jambox_core::br_slider_needs_unison(page, index)
            && !jambox_core::br_unison_gate_open(model.br_params[2]);
        let label = if needs_unison {
            match index {
                0 => "DETUNE↑U",
                3 => "SPRD↑U",
                _ => label,
            }
        } else {
            label
        };
        let mut color = match page {
            0 => 0x458588,
            1 => 0xd79921,
            _ => 0x9d0006,
        };
        if needs_unison {
            color = 0x4a5870;
        }
        let bipolar = if page == 1 && (index == 0 || index == 6 || index == 7) {
            Some(if index == 0 {
                jambox_core::BR_FILTER_CENTER_UNIT
            } else {
                jambox_core::BR_PITCH_CENTER_UNIT
            })
        } else {
            None
        };
        if page == 1 && index == 0 {
            helpers::draw_value_row_slider(
                scene,
                row,
                label,
                &jambox_core::br_filter_display(value),
                value,
                color,
                bipolar,
            );
        } else if page == 1 && (index == 6 || index == 7) {
            helpers::draw_value_row_slider(
                scene,
                row,
                label,
                &jambox_core::br_pitch_display(value),
                value,
                color,
                bipolar,
            );
        } else {
            helpers::draw_row_slider(scene, row, label, value, color, bipolar);
        }
    }
    helpers::draw_on_screen_keyboard(scene, &layout, model);
}
pub(crate) fn draw_br_scope(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.br_scope_rect();
    if model.scope_live {
        paint_scope_grid(scene, rect);
        helpers::draw_live_stereo_scope(scene, rect, model, 0xfe8019);
    } else {
        paint_scope_grid(scene, rect);
        helpers::draw_span_scope(
            scene,
            rect,
            &model.scope_min,
            &model.scope_max,
            0xfe8019,
        );
    }
    scene.text_scaled(
        rect.x + 6,
        rect.y + 4,
        if model.scope_live { "LIVE" } else { "WAVE" },
        0xa89984,
        1,
    );
    let pre = model.status.br_pre_limit_peak;
    let out = model.status.br_out_peak;
    let clip = pre > 0.99 || out > 0.99;
    if clip {
        let flash = (model.frame / 12) % 2 == 0;
        if flash {
            let label = if pre > 0.99 && out <= 0.99 {
                "CLIP+"
            } else {
                "CLIP"
            };
            scene.text_scaled(rect.x + rect.w - 52, rect.y + 4, label, 0x9d0006, 1);
        }
    }
}
