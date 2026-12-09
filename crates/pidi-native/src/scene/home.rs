use super::*;
use super::helpers::*;

pub(crate) fn draw_home(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let scroll = model.home_scroll;
    scene.set_clip(layout.content);
    scene.text_scaled(
        layout.content.x + 12,
        layout.home_title_y(scroll),
        if model.home_edit { "Edit Home" } else { "Home" },
        0xfbf1c7,
        3,
    );
    let edit = layout.home_edit_btn(scroll);
    scene.button(edit, if model.home_edit { 0xd79921 } else { 0x504945 });
    scene.text_centered(
        edit,
        if model.home_edit { "DONE" } else { "EDIT" },
        0xfbf1c7,
        2,
    );
    let grid = layout.home_grid_for(model.home_tile_order.len());
    for (i, mode) in model.home_tile_order.iter().enumerate() {
        let Some((title, color)) = crate::layout::home_tile_meta(*mode) else {
            continue;
        };
        let cell = grid.cell_rect(i, scroll);
        if !cell.intersects(layout.content) {
            continue;
        }
        scene.button(cell, color);
        scene.text_centered(cell, title, 0xfbf1c7, 2);
        if model.home_edit {
            // Small corner cue: slot rank.
            let rank = format!("{}", i + 1);
            scene.text_scaled(cell.x + 6, cell.y + 4, &rank, 0x1d2021, 1);
        }
    }
    scene.clear_clip();
}
