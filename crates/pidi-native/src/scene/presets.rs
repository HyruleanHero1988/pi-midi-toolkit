use super::*;
use super::helpers::*;

pub(crate) fn draw_presets(scene: &mut Scene, model: &NativeModel) {
    for index in 0..8 {
        let cell = model.layout.preset_cell(index);
        let selected = index == model.preset_selected;
        let color = if selected {
            0x5a3060
        } else if model.preset_occupied[index] {
            0x458588
        } else {
            0x3c3836
        };
        scene.fill_rect(cell, color);
        scene.text(
            cell.x + 16,
            cell.y + cell.h / 2 - 4,
            &format!("SLOT {}", index + 1),
            0xfbf1c7,
        );
    }
    scene.fill_rect(model.layout.preset_save, 0x689d6a);
    scene.text(
        model.layout.preset_save.x + 48,
        model.layout.preset_save.y + 24,
        "SAVE",
        0xffffff,
    );
    scene.fill_rect(model.layout.preset_load, 0x458588);
    scene.text(
        model.layout.preset_load.x + 48,
        model.layout.preset_load.y + 24,
        "LOAD",
        0xffffff,
    );
    scene.fill_rect(model.layout.preset_delete, 0x9d0006);
    scene.text(
        model.layout.preset_delete.x + 36,
        model.layout.preset_delete.y + 24,
        "DELETE",
        0xffffff,
    );
    scene.fill_rect(model.layout.preset_factory, 0x504945);
    scene.text(
        model.layout.preset_factory.x + 28,
        model.layout.preset_factory.y + 24,
        "FACTORY RESET",
        0xffffff,
    );
}
