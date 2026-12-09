use super::*;
use super::helpers::*;

pub(crate) fn draw_fm_patches(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "PATCHES", 0xfbf1c7);
    scene.text(160, HUD_H + 12, "tap to load · DEL removes saved", 0xa89984);
    let n = jambox_core::FM_RECIPE_COUNT + model.fm_patches.len();
    let grid = layout.fm_patch_grid(n);
    for index in grid.visible_range(model.fm_patch_scroll) {
        let cell = grid.cell_rect(index, model.fm_patch_scroll);
        if cell.y + cell.h < grid.viewport.y || cell.y > grid.viewport.y + grid.viewport.h {
            continue;
        }
        let (label, on) = if index < jambox_core::FM_RECIPE_COUNT {
            (
                jambox_core::fm_recipe(index).label,
                !model.fm_user_live && index == model.fm_recipe,
            )
        } else {
            let user = index - jambox_core::FM_RECIPE_COUNT;
            let name = model
                .fm_patches
                .get(user)
                .map(|p| p.name.as_str())
                .unwrap_or("");
            (
                name,
                model.fm_user_live && model.fm_user_index == Some(user),
            )
        };
        scene.fill_rect(cell, if on { 0x8ec07c } else { 0x3c3836 });
        scene.text_centered(cell, label, if on { 0x1d2021 } else { 0xfbf1c7 }, 2);
    }
    scene.fill_rect(layout.fm_patch_done(), 0x458588);
    scene.text_centered(layout.fm_patch_done(), "DONE", 0xffffff, 2);
    let can_delete = model.fm_user_live && model.fm_user_index.is_some();
    scene.fill_rect(
        layout.fm_patch_delete(),
        if can_delete { 0x9d0006 } else { 0x3c3836 },
    );
    scene.text_centered(layout.fm_patch_delete(), "DEL", 0xffffff, 2);
}
pub(crate) fn draw_fm_name(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x111111);
    scene.text(24, HUD_H + 8, "NAME THIS PATCH", 0xfbf1c7);
    let entry = layout.fm_name_entry();
    scene.fill_rect(entry, 0x1d2021);
    let shown = if model.fm_name_buf.is_empty() {
        "_"
    } else {
        model.fm_name_buf.as_str()
    };
    scene.text(entry.x + 12, entry.y + 16, shown, 0xfbf1c7);
    for index in 0..crate::layout::fm_name_key_count() {
        let key = layout.fm_name_key(index);
        let label = crate::layout::fm_name_key_label(index);
        let color = if label == "DEL" { 0x9d0006 } else { 0x3c3836 };
        scene.fill_rect(key, color);
        scene.text_centered(key, label, 0xfbf1c7, 2);
    }
    scene.fill_rect(layout.fm_name_ok(), 0x689d6a);
    scene.text_centered(layout.fm_name_ok(), "OK", 0x1d2021, 2);
    scene.fill_rect(layout.fm_name_cancel(), 0x504945);
    scene.text_centered(layout.fm_name_cancel(), "CANCEL", 0xfbf1c7, 2);
}
pub(crate) fn draw_fm(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    if model.fm_name_open {
        fm::draw_fm_name(scene, model);
        return;
    }
    if model.fm_patches_open {
        fm::draw_fm_patches(scene, model);
        return;
    }

    scene.fill_rect(layout.fm_patch_button(), 0x458588);
    scene.text_centered(
        layout.fm_patch_button(),
        &format!("PATCH  {}", model.fm_patch_name),
        0xffffff,
        2,
    );
    scene.fill_rect(layout.fm_undo(), 0x504945);
    scene.text_centered(layout.fm_undo(), "UNDO", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_save(), 0x689d6a);
    scene.text_centered(layout.fm_save(), "SAVE", 0x1d2021, 2);
    scene.fill_rect(layout.fm_clear(), 0x9d0006);
    scene.text_centered(layout.fm_clear(), "CLEAR", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_oct_down(), 0x504945);
    scene.text_centered(layout.fm_oct_down(), "OCT-", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_oct_up(), 0x504945);
    scene.text_centered(layout.fm_oct_up(), "OCT+", 0xfbf1c7, 2);
    scene.fill_rect(layout.fm_mono(), if model.fm_mono { 0x83a598 } else { 0x504945 });
    scene.text_centered(
        layout.fm_mono(),
        "MONO",
        if model.fm_mono { 0x1d2021 } else { 0xfbf1c7 },
        2,
    );

    fm::draw_fm_graph(scene, model);
    fm::draw_fm_scope(scene, model);

    const LABELS: [&str; Layout::FM_SLIDER_COUNT] = ["RATIO", "OUT", "FOLD", "ENV", "WIDE", "GLIDE"];
    for index in 0..Layout::FM_SLIDER_COUNT {
        let col = layout.fm_slider(index);
        let value = match index {
            4 => model.fm_width,
            5 => model.fm_glide,
            _ => model.fm_params[index],
        };
        let color = match index {
            2 => 0xfe8019,
            4 => 0x83a598,
            5 => 0xd3869b,
            _ => 0x8ec07c,
        };
        helpers::draw_column_slider(scene, col, LABELS[index], value, color, 1);
    }
    scene.text_centered(
        layout.fm_ratio_readout(),
        jambox_core::clang_label(model.fm_params[0]),
        0xa89984,
        2,
    );

    helpers::draw_on_screen_keyboard(scene, &layout, model);
}
pub(crate) fn draw_fm_graph(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.fm_graph();
    scene.fill_rect(rect, 0x1a1a12);

    let r = Layout::FM_OP_RADIUS as f32;
    let extent = model.layout.fm_op_extent();
    for src in 0..jambox_core::FM_OP_COUNT {
        for dst in 0..jambox_core::FM_OP_COUNT {
            let amount = model.fm_matrix[src][dst];
            if amount < 0.04 {
                continue;
            }
            let color = jambox_core::OP_COLORS[src];
            if src == dst {
                let (cx, cy) = model.layout.fm_op_center(src);
                scene.stroke_disc(
                    cx as f32,
                    cy as f32,
                    (r + 6.0 + amount * 10.0).min(extent),
                    3.0,
                    color,
                    0x1a1a12,
                );
            } else {
                let (x0, y0) = model.layout.fm_op_center(src);
                let (x1, y1) = model.layout.fm_op_center(dst);
                stroke_fm_link(
                    scene, x0 as f32, y0 as f32, x1 as f32, y1 as f32, r, amount, color,
                );
            }
        }
    }

    if let Some((from, px, py)) = model.fm_drag() {
        let (x0, y0) = model.layout.fm_op_center(from);
        stroke_scope_seg(
            scene,
            x0 as f32,
            y0 as f32,
            px as f32,
            py as f32,
            jambox_core::OP_COLORS[from],
        );
        scene.fill_disc(px as f32, py as f32, 5.0, jambox_core::OP_COLORS[from]);
    }

    for index in 0..jambox_core::FM_OP_COUNT {
        let (cx, cy) = model.layout.fm_op_center(index);
        let op = model.fm_ops[index];
        let heard = op.audio > 0.05;
        let selected = index == model.fm_selected;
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
pub(crate) fn draw_fm_scope(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.fm_scope();
    if model.scope_live {
        paint_scope_grid(scene, rect);
        helpers::draw_live_stereo_scope(scene, rect, model, 0x8ec07c);
    } else {
        let mut cycle = [0.0f32; 256];
        jambox_core::FmSynth::preview_cycle(model.fm_patch(), &mut cycle);
        helpers::draw_cycle_scope(scene, rect, &cycle, 0x8ec07c);
    }
    scene.text_scaled(
        rect.x + 6,
        rect.y + 4,
        if model.scope_live { "LIVE" } else { "WAVE" },
        0xa89984,
        1,
    );
}
