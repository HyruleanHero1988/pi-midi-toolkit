use super::*;
use super::helpers::*;

pub(crate) fn draw_wave(scene: &mut Scene, model: &NativeModel) {
    let content = if model.wave_fullscreen {
        crate::layout::Rect {
            x: 0,
            y: 0,
            w: crate::layout::SCREEN_W,
            h: crate::layout::SCREEN_H,
        }
    } else {
        model.layout.content
    };
    scene.fill_rect(content, 0x0c0c10);
    if model.wave_setup {
        wave::draw_wave_setup(scene, model);
        return;
    }
    let traces = [
        (model.wave_signals[0], model.wave_left.as_slice()),
        (model.wave_signals[1], model.wave_right.as_slice()),
        (model.wave_signals[2], model.wave_sub.as_slice()),
    ];
    for (signal, samples) in traces {
        let pts = crate::wave_viz::trace(signal, samples, content);
        scene.stroke(&pts, signal.color(), signal.thickness);
    }
    if model.wave_fullscreen {
        return;
    }
    let chrome = crate::wave_viz::chrome(content);
    scene.button(chrome.setup, 0x076678);
    scene.text_centered(chrome.setup, "SETUP", 0xfbf1c7, 2);
}
pub(crate) fn draw_wave_setup(scene: &mut Scene, model: &NativeModel) {
    let content = model.layout.content;
    let chrome = crate::wave_viz::chrome(content);
    const NAMES: [&str; 3] = ["LEFT", "RIGHT", "SUB"];
    for (i, col) in chrome.cols.iter().enumerate() {
        let signal = model.wave_signals[i];
        scene.text(col.orient.x, content.y + 8, NAMES[i], 0xfbf1c7);
        scene.button(col.orient, 0x3c3836);
        scene.text_centered(col.orient, signal.orient.label(), 0xfbf1c7, 2);
        let values = [
            (signal.orient.offset_label(), signal.offset),
            ("THICK", crate::wave_viz::thick_unit(signal.thickness)),
            ("AMP", crate::wave_viz::amp_unit(signal.amplitude)),
            ("R", signal.rgb[0] as f32 / 255.0),
            ("G", signal.rgb[1] as f32 / 255.0),
            ("B", signal.rgb[2] as f32 / 255.0),
        ];
        for (row, (label, unit)) in col.rows.iter().zip(values) {
            wave::draw_wave_slider(scene, *row, label, unit, signal.color());
        }
    }
    wave::draw_wave_slider(
        scene,
        chrome.cutoff,
        "SPLIT",
        crate::wave_viz::cutoff_unit(model.wave_sub_hz),
        0xcc241d,
    );
    scene.button(
        chrome.bypass,
        if model.input_bypass { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(
        chrome.bypass,
        if model.input_bypass { "DRY" } else { "BYP" },
        if model.input_bypass { 0x1d2021 } else { 0xfbf1c7 },
        2,
    );
    scene.button(
        chrome.history,
        if model.punch_history { 0x689d6a } else { 0x3c3836 },
    );
    scene.text_centered(
        chrome.history,
        if model.punch_history { "HIST" } else { "HIST OFF" },
        if model.punch_history { 0x1d2021 } else { 0xfbf1c7 },
        2,
    );
    scene.button(chrome.done, 0x689d6a);
    scene.text_centered(chrome.done, "DONE", 0x1d2021, 2);
}
pub(crate) fn draw_wave_slider(
    scene: &mut Scene,
    row: crate::layout::Rect,
    label: &str,
    unit: f32,
    color: u32,
) {
    helpers::draw_row_slider(scene, row, label, unit, color, None);
}
