use super::*;
use super::helpers::*;

pub(crate) fn draw_synth_vib(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "VIBRATO", 0xfbf1c7);
    scene.text(
        200,
        HUD_H + 10,
        "depth · rate · wheel / always-on",
        0xa89984,
    );

    let always = layout.synth_vib_always();
    let on = model.vibrato_always > 0.01;
    scene.button(always, if on { 0xb16286 } else { 0x3c3836 });
    scene.text_centered(
        always,
        if on { "ON - ALWAYS" } else { "WHEEL - MOD" },
        0xffffff,
        2,
    );

    let depth_down = layout.synth_vib_depth_down();
    let depth_label = layout.synth_vib_depth_label();
    let depth_up = layout.synth_vib_depth_up();
    scene.button(depth_down, 0x504945);
    scene.text_centered(depth_down, "DEPTH -", 0xffffff, 2);
    scene.fill_rect(depth_label, 0x1d2021);
    scene.text_centered(
        depth_label,
        &format!("{:.2} st", model.vibrato_depth),
        0xfbf1c7,
        2,
    );
    scene.button(depth_up, 0x504945);
    scene.text_centered(depth_up, "DEPTH +", 0xffffff, 2);

    let rate_down = layout.synth_vib_rate_down();
    let rate_label = layout.synth_vib_rate_label();
    let rate_up = layout.synth_vib_rate_up();
    scene.button(rate_down, 0x504945);
    scene.text_centered(rate_down, "RATE -", 0xffffff, 2);
    scene.fill_rect(rate_label, 0x1d2021);
    scene.text_centered(
        rate_label,
        &format!("{:.1} Hz", model.vibrato_rate),
        0xfbf1c7,
        2,
    );
    scene.button(rate_up, 0x504945);
    scene.text_centered(rate_up, "RATE +", 0xffffff, 2);

    scene.fill_rect(layout.synth_pick_done, 0x458588);
    scene.text_centered(layout.synth_pick_done, "DONE", 0xffffff, 2);
}
pub(crate) fn draw_synth(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;

    if model.synth_vib_open {
        synth::draw_synth_vib(scene, model);
        return;
    }

    if model.synth_pick_a.is_some() {
        let pick_a = model.synth_pick_a.unwrap_or(true);
        scene.text(
            24,
            HUD_H + 4,
            if pick_a {
                "MORPH PAIR · tap A · drag to scroll"
            } else {
                "MORPH PAIR · tap B · drag to scroll"
            },
            0xfbf1c7,
        );
        helpers::draw_scroll_wave_grid(
            scene,
            &layout,
            model,
            model.synth_pick_scroll,
            model.morph_a,
            model.morph_b,
            None,
        );
        scene.fill_rect(layout.synth_pick_save_as, 0x689d6a);
        scene.text_centered(layout.synth_pick_save_as, "SAVE AS", 0xffffff, 2);
        scene.fill_rect(layout.synth_pick_done, 0x458588);
        scene.text_centered(layout.synth_pick_done, "DONE", 0xffffff, 2);
        return;
    }

    const LABELS: [&str; Layout::SYNTH_SLIDER_COUNT] =
        ["MORPH", "TONE", "LEVEL", "DRIFT", "WIDTH"];

    let a = waves::short_label(model.wave_label(model.morph_a));
    let b = waves::short_label(model.wave_label(model.morph_b));
    scene.fill_rect(layout.synth_wave_a, 0xb16286);
    scene.text(
        layout.synth_wave_a.x + 12,
        layout.synth_wave_a.y + 16,
        &format!("A · {a}"),
        0xffffff,
    );
    scene.fill_rect(layout.synth_wave_b, 0x458588);
    scene.text(
        layout.synth_wave_b.x + 12,
        layout.synth_wave_b.y + 16,
        &format!("B · {b}"),
        0xffffff,
    );
    scene.fill_rect(layout.synth_swap, 0x504945);
    scene.text(
        layout.synth_swap.x + 16,
        layout.synth_swap.y + 16,
        "SWAP",
        0xffffff,
    );
    let vib_on = model.vibrato_always > 0.01;
    scene.fill_rect(layout.synth_vib, if vib_on { 0xb16286 } else { 0x458588 });
    scene.text_centered(layout.synth_vib, "VIB", 0xffffff, 2);
    scene.fill_rect(layout.synth_save_as, 0x689d6a);
    scene.text_centered(layout.synth_save_as, "SAVE", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);
    let oct_label = {
        let midi = (60i16 + model.synth_octave as i16 * 12).clamp(24, 108) as u8;
        let octave = (midi as i32 / 12) - 1;
        format!("C{octave}")
    };
    helpers::draw_synth_scope(scene, model);
    scene.text_scaled(
        layout.synth_scope_rect().x + 6,
        layout.synth_scope_rect().y + 4,
        &format!(
            "{} {} {:.1}st {:.0}Hz {}",
            if model.scope_live { "LIVE" } else { "WAVE" },
            oct_label,
            model.vibrato_depth,
            model.vibrato_rate,
            if vib_on { "ON" } else { "WHL" }
        ),
        0xa89984,
        1,
    );

    for index in 0..Layout::SYNTH_SLIDER_COUNT {
        let row = layout.synth_slider(index);
        let value = model.synth_slider_value(index);
        let color = match index {
            0 => 0xb16286,
            3 => 0x83a598,
            4 => 0x458588,
            _ => 0x689d6a,
        };
        let bipolar = if index == 3 { Some(0.5) } else { None };
        helpers::draw_row_slider(scene, row, LABELS[index], value, color, bipolar);
    }

    helpers::draw_on_screen_keyboard(scene, &layout, model);
}
