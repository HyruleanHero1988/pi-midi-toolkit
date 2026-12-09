use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn drum_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row_from_bottom = (index / 4) as i32;
        let row_from_top = 3 - row_from_bottom;
        let gw = self.drums.w / 4;
        let gh = self.drums.h / 4;
        Rect {
            x: self.drums.x + col * gw + 2,
            y: self.drums.y + row_from_top * gh + 2,
            w: gw - 4,
            h: gh - 4,
        }
    }
    pub fn division_cell(&self, index: usize) -> Rect {
        let n = 4i32;
        let w = self.kit_divisions.w / n;
        Rect {
            x: self.kit_divisions.x + (index as i32) * w + 2,
            y: self.kit_divisions.y + 4,
            w: w - 4,
            h: self.kit_divisions.h - 8,
        }
    }
    pub fn kit_macro_cell(&self, index: usize) -> Rect {
        self.kit_edit_slider(index)
    }
    pub fn kit_edit_scope(&self) -> Rect {
        Rect {
            x: 24,
            y: HUD_H + 36,
            w: 752,
            h: 128,
        }
    }
    pub fn kit_edit_slider(&self, index: usize) -> Rect {
        let n = 5i32;
        let w = self.kit_macros.w / n;
        Rect {
            x: self.kit_macros.x + (index as i32) * w,
            y: self.kit_macros.y,
            w,
            h: self.kit_macros.h,
        }
    }
    pub fn kit_edit_play(&self) -> Rect {
        Rect {
            x: 24,
            y: self.content.y + self.content.h - 56,
            w: 240,
            h: 48,
        }
    }
    pub fn kit_division_cell(&self, index: usize) -> Rect {
        self.division_cell(index)
    }
    pub fn kit_repeat_choice_cell(&self, index: usize) -> Rect {
        let cols = 4i32;
        let rows = 2i32;
        let i = (index % crate::model::RepeatDivisionChoice::ALL.len()) as i32;
        let col = i % cols;
        let row = i / cols;
        let gw = self.kit_divisions.w / cols;
        let gh = self.kit_divisions.h / rows;
        Rect {
            x: self.kit_divisions.x + col * gw + 8,
            y: self.kit_divisions.y + row * gh + 8,
            w: gw - 16,
            h: gh - 16,
        }
    }
    pub fn kit_pad_cell(&self, screen_index: usize) -> Rect {
        let col = (screen_index % 4) as i32;
        let row = (screen_index / 4) as i32;
        let gw = self.kit_grid.w / 4;
        let gh = self.kit_grid.h / 4;
        Rect {
            x: self.kit_grid.x + col * gw + 3,
            y: self.kit_grid.y + row * gh + 3,
            w: gw - 6,
            h: gh - 6,
        }
    }
    pub(super) fn hit_drums(&self, px: i32, py: i32) -> Hit {
        // Edit drilldown uses a different hit map (callers pass via layout.hit with mode).
        for index in 0..16 {
            if self.kit_pad_cell(index).contains(px, py) {
                let cell = crate::phrases::PHRASE_GRID_CELLS[index];
                let note = self.pad_notes[cell];
                return Hit::Drum { index, note };
            }
        }
        if self.kit_note_repeat.contains(px, py) {
            return Hit::KitNoteRepeat;
        }
        if self.kit_repeat_lock.contains(px, py) {
            return Hit::KitRepeatLock;
        }
        if self.kit_wave.contains(px, py) {
            return Hit::KitWave;
        }
        if self.kit_all.contains(px, py) {
            return Hit::KitAllDrums;
        }
        Hit::None
    }
    pub fn hit_kit_edit(&self, px: i32, py: i32) -> Hit {
        if self.kit_edit_play().contains(px, py) {
            return Hit::KitPlay;
        }
        for index in 0..5 {
            if self.kit_edit_slider(index).contains(px, py) {
                return Hit::KitSlider(index);
            }
        }
        if self.kit_edit_scope().contains(px, py) {
            return Hit::KitPlay;
        }
        Hit::None
    }
    pub fn kit_repeat_lock_row(&self) -> Rect {
        Rect {
            x: 24,
            y: self.content.y + self.content.h - 56,
            w: 752,
            h: 48,
        }
    }
    pub fn hit_kit_repeat(&self, px: i32, py: i32) -> Hit {
        if self.kit_repeat_lock_row().contains(px, py) {
            return Hit::KitRepeatLock;
        }
        for index in 0..crate::model::RepeatDivisionChoice::ALL.len() {
            if self.kit_repeat_choice_cell(index).contains(px, py) {
                return Hit::Division(index);
            }
        }
        Hit::None
    }
}
