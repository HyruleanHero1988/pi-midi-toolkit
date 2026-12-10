//! First Love home mode drawing (separate from FM chrome).

use crate::layout::{fm_name_key_label, Layout, Rect, HUD_H};
use crate::model::NativeModel;
use crate::scene::Scene;
use jambox_core::{self, LOVE_OP_COUNT};

pub fn draw(scene: &mut Scene, model: &NativeModel) {
    if model.love_name_open {
        draw_name(scene, model);
        return;
    }
    if model.love_tuning_open {
        draw_tuning_list(scene, model);
        return;
    }
    if model.love_patches_open {
        draw_patches(scene, model);
        return;
    }

    let layout = model.layout;
    scene.fill_rect(layout.fm_patch_button(), 0x458588);
    let tune_hint = if model.love_tuning.cents.is_empty() {
        "12-TET".to_string()
    } else {
        model.love_tuning.scl.clone()
    };
    scene.text_centered(
        layout.fm_patch_button(),
        &format!("PATCH  {}", model.love_patch_name),
        0xffffff,
        2,
    );
    scene.fill_rect(layout.fm_undo(), 0x504945);
    scene.text_centered(layout.fm_undo(), "UNDO", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_save(), 0x689d6a);
    scene.text_centered(layout.fm_save(), "SAVE", 0x1d2021, 2);
    scene.fill_rect(layout.fm_clear(), 0x9d0006);
    scene.text_centered(layout.fm_clear(), "CLEAR", 0xfbf1c7, 2);
    scene.fill_rect(layout.love_tuning_button(), 0x665c54);
    scene.text_centered(layout.love_tuning_button(), "TUNE", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_oct_up(), 0x504945);
    scene.text_centered(layout.fm_oct_up(), "OCT+", 0xfbf1c7, 2);
    scene.fill_rect(
        layout.fm_mono(),
        if model.love_mono { 0x83a598 } else { 0x504945 },
    );
    scene.text_centered(
        layout.fm_mono(),
        "MONO",
        if model.love_mono { 0x1d2021 } else { 0xfbf1c7 },
        2,
    );
    scene.text_scaled(
        layout.love_tuning_button().x,
        layout.love_tuning_button().y + 46,
        &tune_hint,
        0xa89984,
        1,
    );

    draw_graph(scene, model);
    draw_scope(scene, model);

    const LABELS: [&str; Layout::FM_SLIDER_COUNT] = ["RATIO", "OUT", "FOLD", "ENV", "WIDE", "GLIDE"];
    for index in 0..Layout::FM_SLIDER_COUNT {
        let col = layout.fm_slider(index);
        let value = match index {
            4 => model.love_width,
            5 => model.love_glide,
            _ => model.love_params[index],
        };
        let color = match index {
            2 => 0xfe8019,
            4 => 0x83a598,
            5 => 0xd3869b,
            _ => 0x8ec07c,
        };
        draw_column_slider(scene, col, LABELS[index], value, color, 1);
    }
    scene.text_centered(
        layout.fm_ratio_readout(),
        jambox_core::clang_label(model.love_params[0]),
        0xa89984,
        2,
    );

    crate::scene::draw_love_keyboard(scene, &layout, model);
}

fn draw_patches(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "PATCHES", 0xfbf1c7);
    let n = jambox_core::LOVE_RECIPE_COUNT + model.love_patches.len();
    let grid = layout.fm_patch_grid(n);
    for index in grid.visible_range(model.love_patch_scroll) {
        let cell = grid.cell_rect(index, model.love_patch_scroll);
        if cell.y + cell.h < grid.viewport.y || cell.y > grid.viewport.y + grid.viewport.h {
            continue;
        }
        let (label, on) = if index < jambox_core::LOVE_RECIPE_COUNT {
            (
                jambox_core::love_recipe(index).label,
                !model.love_user_live && index == model.love_recipe,
            )
        } else {
            let user = index - jambox_core::LOVE_RECIPE_COUNT;
            let name = model
                .love_patches
                .get(user)
                .map(|p| p.name.as_str())
                .unwrap_or("");
            (
                name,
                model.love_user_live && model.love_user_index == Some(user),
            )
        };
        scene.fill_rect(cell, if on { 0xd3869b } else { 0x3c3836 });
        scene.text_centered(cell, label, if on { 0x1d2021 } else { 0xfbf1c7 }, 2);
    }
    scene.fill_rect(layout.fm_patch_done(), 0x458588);
    scene.text_centered(layout.fm_patch_done(), "DONE", 0xffffff, 2);
    let can_delete = model.love_user_live && model.love_user_index.is_some();
    scene.fill_rect(
        layout.fm_patch_delete(),
        if can_delete { 0x9d0006 } else { 0x3c3836 },
    );
    scene.text_centered(layout.fm_patch_delete(), "DEL", 0xffffff, 2);
}

pub fn draw_tuning_list(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let entries = model.love_scl_entries();
    let n = 1 + entries.len();
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "TUNING (.scl)", 0xfbf1c7);
    scene.text(24, HUD_H + 28, "love-tuning/ on disk", 0xa89984);
    let grid = layout.fm_patch_grid(n);
    for index in grid.visible_range(model.love_tuning_scroll) {
        let cell = grid.cell_rect(index, model.love_tuning_scroll);
        let (label, on) = if index == 0 {
            (
                "12-TET",
                model.love_tuning.cents.is_empty(),
            )
        } else {
            let entry = entries.get(index - 1).unwrap();
            (
                entry.name.as_str(),
                !model.love_tuning.cents.is_empty()
                    && model.love_tuning.scl.contains(&entry.name),
            )
        };
        scene.fill_rect(cell, if on { 0xd3869b } else { 0x3c3836 });
        scene.text_centered(cell, label, if on { 0x1d2021 } else { 0xfbf1c7 }, 2);
    }
    scene.fill_rect(layout.fm_patch_done(), 0x458588);
    scene.text_centered(layout.fm_patch_done(), "DONE", 0xffffff, 2);
}

fn draw_name(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "NAME THIS PATCH", 0xfbf1c7);
    let entry = layout.fm_name_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.love_name_buf.is_empty() {
        "_"
    } else {
        model.love_name_buf.as_str()
    };
    scene.text_centered(entry, shown, 0xfbf1c7, 2);
    for index in 0..40 {
        let key = layout.fm_name_key(index);
        scene.fill_rect(key, 0x3c3836);
        scene.text_centered(key, fm_name_key_label(index), 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.fm_name_ok(), 0x689d6a);
    scene.text_centered(layout.fm_name_ok(), "OK", 0x1d2021, 2);
    scene.fill_rect(layout.fm_name_cancel(), 0x9d0006);
    scene.text_centered(layout.fm_name_cancel(), "CANCEL", 0xfbf1c7, 2);
}

fn draw_graph(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.fm_graph();
    scene.fill_rect(rect, 0x1a1a12);
    let r = Layout::FM_OP_RADIUS as f32;
    let extent = model.layout.fm_op_extent();
    for src in 0..LOVE_OP_COUNT {
        for dst in 0..LOVE_OP_COUNT {
            let amount = model.love_matrix[src][dst];
            if amount < 0.04 {
                continue;
            }
            let color = jambox_core::OP_COLORS[src];
            if src == dst {
                let (cx, cy) = model.layout.love_op_center(src);
                scene.stroke_disc(
                    cx as f32,
                    cy as f32,
                    (r + 6.0 + amount * 10.0).min(extent),
                    3.0,
                    color,
                    0x1a1a12,
                );
            } else {
                let (x0, y0) = model.layout.love_op_center(src);
                let (x1, y1) = model.layout.love_op_center(dst);
                stroke_link(scene, x0 as f32, y0 as f32, x1 as f32, y1 as f32, r, amount, color);
            }
        }
    }
    if let Some((from, px, py)) = model.love_drag() {
        let (x0, y0) = model.layout.love_op_center(from);
        scene.fill(px as f32 - 1.0, py as f32 - 1.0, 3.0, 3.0, jambox_core::OP_COLORS[from]);
        let _ = (x0, y0);
    }
    for index in 0..LOVE_OP_COUNT {
        let (cx, cy) = model.layout.love_op_center(index);
        let op = model.love_ops[index];
        let heard = op.audio > 0.05;
        let selected = index == model.love_selected;
        let radius = (r + if selected { 4.0 } else { 0.0 } + op.fold * 4.0).min(extent - 5.0);
        let color = jambox_core::OP_COLORS[index];
        if selected {
            scene.fill_disc(cx as f32, cy as f32, radius + 5.0, 0xfbf1c7);
        }
        scene.fill_disc(cx as f32, cy as f32, radius, color);
        if heard {
            scene.fill_disc(cx as f32, cy as f32, radius * 0.42, 0x1d2021);
        }
        let label = Rect {
            x: cx - 10,
            y: cy - 8,
            w: 20,
            h: 16,
        };
        scene.text_centered(
            label,
            jambox_core::OP_NAMES[index],
            if heard { 0xfbf1c7 } else { 0x1d2021 },
            1,
        );
    }
}

fn draw_scope(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.love_scope();
    crate::scene::paint_scope_grid_pub(scene, rect);
    if model.scope_live {
        crate::scene::draw_live_stereo_scope_pub(scene, rect, model, 0xd3869b);
    } else {
        let mut cycle = [0.0f32; 256];
        jambox_core::LoveSynth::preview_cycle(model.love_patch(), &mut cycle);
        crate::scene::draw_cycle_scope_pub(scene, rect, &cycle, 0xd3869b);
    }
    scene.text_scaled(
        rect.x + 6,
        rect.y + 4,
        if model.scope_live { "LIVE" } else { "WAVE" },
        0xa89984,
        1,
    );
}

fn stroke_link(
    scene: &mut Scene,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    amount: f32,
    color: u32,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = dx.hypot(dy).max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let sx = x0 + ux * (radius + 2.0);
    let sy = y0 + uy * (radius + 2.0);
    let ex = x1 - ux * (radius + 4.0);
    let ey = y1 - uy * (radius + 4.0);
    let steps = ((len * 0.5) as i32).clamp(8, 32);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let x = sx + (ex - sx) * t;
        let y = sy + (ey - sy) * t;
        let w = 2.0 + amount * 3.0;
        scene.fill(x - w * 0.5, y - w * 0.5, w, w, color);
    }
}

fn draw_column_slider(
    scene: &mut Scene,
    col: Rect,
    label: &str,
    value: f32,
    fill_color: u32,
    label_scale: i32,
) {
    scene.fill_rect(col, 0x20202c);
    let label_h = 20.min((col.h / 3).max(16));
    let label_band = Rect {
        x: col.x,
        y: col.y + 2,
        w: col.w,
        h: label_h,
    };
    scene.text_centered(label_band, label, 0xa89984, label_scale);
    let inset = 3i32.max((col.w / 10).min(6));
    let inner = Rect {
        x: col.x + inset,
        y: col.y + inset,
        w: col.w - inset * 2,
        h: col.h - inset * 2,
    };
    let fill_h = (inner.h as f32 * value.clamp(0.0, 1.0)) as i32;
    scene.fill_rect(
        Rect {
            x: inner.x,
            y: inner.y + inner.h - fill_h,
            w: inner.w,
            h: fill_h,
        },
        fill_color,
    );
}