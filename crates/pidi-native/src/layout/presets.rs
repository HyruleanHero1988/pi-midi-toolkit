use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn preset_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let gw = self.preset_grid.w / 4;
        let gh = self.preset_grid.h / 2;
        Rect {
            x: self.preset_grid.x + col * gw + 4,
            y: self.preset_grid.y + row * gh + 4,
            w: gw - 8,
            h: gh - 8,
        }
    }
    pub(super) fn hit_presets(&self, px: i32, py: i32) -> Hit {
        if self.preset_save.contains(px, py) {
            return Hit::PresetSave;
        }
        if self.preset_load.contains(px, py) {
            return Hit::PresetLoad;
        }
        if self.preset_delete.contains(px, py) {
            return Hit::PresetDelete;
        }
        if self.preset_factory.contains(px, py) {
            return Hit::PresetFactory;
        }
        for index in 0..8 {
            if self.preset_cell(index).contains(px, py) {
                return Hit::PresetSlot(index);
            }
        }
        Hit::None
    }
}
