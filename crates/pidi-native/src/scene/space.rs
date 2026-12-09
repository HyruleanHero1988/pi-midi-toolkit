use super::*;
use super::helpers::*;

pub(crate) fn draw_space(scene: &mut Scene, model: &NativeModel) {
    use jambox_core::{
        SPACE_SLIDER_LABELS, SPACE_UI_AZIM, SPACE_UI_DIST, SPACE_UI_DOPPLER, SPACE_UI_ELEV,
        SPACE_UI_LEVEL, SPACE_UI_RANGE, SPACE_UI_ROOM, SPACE_UI_SPREAD,
    };
    let layout = model.layout;
    scene.fill_rect(layout.synth_oct_down, 0x504945);
    scene.text_centered(layout.synth_oct_down, "OCT-", 0xffffff, 2);
    scene.fill_rect(layout.synth_oct_up, 0x504945);
    scene.text_centered(layout.synth_oct_up, "OCT+", 0xffffff, 2);

    space::draw_space_pad(scene, model);

    for index in 0..Layout::SPACE_SLIDER_COUNT {
        let (color, mid) = match index {
            SPACE_UI_AZIM | SPACE_UI_ELEV => (0x458588, Some(0.5)),
            SPACE_UI_DIST | SPACE_UI_RANGE => (0xb57614, None),
            SPACE_UI_ROOM | SPACE_UI_SPREAD | SPACE_UI_DOPPLER => (0x8f3f71, None),
            SPACE_UI_LEVEL => (0x689d6a, None),
            _ => (0x504945, None),
        };
        helpers::draw_value_row_slider(
            scene,
            layout.space_slider(index),
            SPACE_SLIDER_LABELS[index],
            &model.space_slider_text(index),
            model.space_slider_value(index),
            color,
            mid,
        );
    }
    helpers::draw_on_screen_keyboard(scene, &layout, model);
}
pub(crate) fn draw_space_pad(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let pad = layout.space_pad_rect();
    let (cx, cy, radius) = layout.space_pad_circle();
    let (fx, fy, fr) = (cx as f32, cy as f32, radius as f32);
    let bg = 0x1a1a22;
    let disc = 0x22222e;
    scene.fill_rect(pad, bg);
    scene.stroke_disc(fx, fy, fr, 2.0, 0x665c54, disc);
    let head_r = fr * jambox_core::SPACE_PAD_HEAD_RADIUS;
    // Outermost first: each ring repaints its inside with the disc colour.
    for ring in [0.75f32, 0.5, 0.25] {
        let r = head_r + (fr - head_r) * ring;
        scene.stroke_disc(fx, fy, r, 1.0, 0x3c3836, disc);
    }
    scene.fill_rect(
        Rect {
            x: cx - radius + 2,
            y: cy,
            w: 2 * radius - 4,
            h: 1,
        },
        0x3c3836,
    );
    scene.fill_rect(
        Rect {
            x: cx,
            y: cy - radius + 2,
            w: 1,
            h: 2 * radius - 4,
        },
        0x3c3836,
    );

    let caption = Layout::SPACE_CAPTION_H;
    scene.text_centered(
        Rect {
            x: pad.x,
            y: cy - radius - caption,
            w: pad.w,
            h: caption,
        },
        "FRONT",
        0xa89984,
        2,
    );
    scene.text_centered(
        Rect {
            x: pad.x,
            y: cy + radius,
            w: pad.w,
            h: caption,
        },
        "BACK",
        0xa89984,
        2,
    );
    let side_w = 22;
    for (x, label) in [(cx - radius + 6, "L"), (cx + radius - 6 - side_w, "R")] {
        scene.text_centered(
            Rect {
                x,
                y: cy - 12,
                w: side_w,
                h: 24,
            },
            label,
            0x7c6f64,
            2,
        );
    }

    let space = model.space;
    let to_screen = |azim: f32, dist: f32| {
        let (x, y) = jambox_core::space_polar_to_pad(azim, dist);
        (fx + x * fr, fy - y * fr)
    };
    let (sx, sy) = to_screen(space.azim, space.dist);
    scene.stroke(&[(fx, fy), (sx, sy)], 0x504945, 2.0);

    scene.fill_disc(fx - head_r, fy, 4.0, 0x7c6f64);
    scene.fill_disc(fx + head_r, fy, 4.0, 0x7c6f64);
    scene.fill_disc(fx, fy - head_r, 4.0, 0x7c6f64);
    scene.fill_disc(fx, fy, head_r, 0x665c54);

    if space.spread > 0.01 {
        let half = space.width_deg() / 2.0 / 360.0;
        for side in [-1.0f32, 1.0] {
            let azim = (space.azim + side * half).rem_euclid(1.0);
            let (x, y) = to_screen(azim, space.dist);
            scene.fill_disc(x, y, 6.0, 0x7c4a20);
        }
    }
    let lift = (space.elevation_deg() / 90.0).clamp(-1.0, 1.0);
    let dot_r = 10.0 * (1.0 + 0.6 * lift);
    let dot = if lift < -0.05 { 0xaf3a03 } else { 0xfe8019 };
    scene.fill_disc(sx, sy, dot_r + 2.0, 0x1d2021);
    scene.fill_disc(sx, sy, dot_r, dot);
}
