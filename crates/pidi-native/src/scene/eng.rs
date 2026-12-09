use super::*;
use super::helpers::*;

pub(crate) fn draw_eng(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let id = jambox_core::ClipperEngineId::from_index(model.eng_engine);
    let meta = jambox_core::clipper_engine_meta(id);
    let labels = id.param_labels();

    scene.fill_rect(layout.br_preset_button(0), 0x504945);
    scene.text_cell(
        layout.br_preset_button(0),
        "PREV",
        0xffffff,
        2,
        TextAlign::Center,
    );
    scene.fill_rect(layout.br_preset_button(1), 0x504945);
    scene.text_cell(
        layout.br_preset_button(1),
        "NEXT",
        0xffffff,
        2,
        TextAlign::Center,
    );
    let title = format!(
        "{} #{}{}",
        meta.name,
        meta.clipper_index,
        if meta.ported { "" } else { " (soon)" }
    );
    let title_anchor = layout.br_preset_button(2);
    let title_rect = Rect {
        x: title_anchor.x,
        y: layout.content.y + 8,
        w: (layout.synth_sliders.x + layout.synth_sliders.w - title_anchor.x).max(1),
        h: 40,
    };
    scene.text_cell(title_rect, &title, 0xfbf1c7, 2, TextAlign::Left);

    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);
    // Same MONO chrome as FM; only meaningful for ACID (default on).
    if id == jambox_core::ClipperEngineId::Acid {
        scene.fill_rect(
            layout.eng_mono(),
            if model.acid_mono { 0x83a598 } else { 0x504945 },
        );
        scene.text_centered(
            layout.eng_mono(),
            "MONO",
            if model.acid_mono { 0x1d2021 } else { 0xfbf1c7 },
            2,
        );
    }

    for index in 0..Layout::ENG_SLIDER_COUNT {
        let label = labels[index];
        if label.is_empty() {
            continue;
        }
        let row = layout.br_slider(index);
        let value = model.eng_slider_value(index);
        let color = if meta.ported { 0x6d2a8a } else { 0x4a5870 };
        helpers::draw_row_slider(scene, row, label, value, color, None);
    }
    helpers::draw_on_screen_keyboard(scene, &layout, model);
}
