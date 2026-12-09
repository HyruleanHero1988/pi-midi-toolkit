use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn br_preset_button(&self, index: usize) -> Rect {
        let w = 118;
        let gap = 8;
        Rect {
            x: 12 + (index as i32) * (w + gap),
            y: self.content.y + 8,
            w,
            h: 40,
        }
    }
    pub fn br_page_button(&self, index: usize) -> Rect {
        let w = 72;
        let gap = 6;
        Rect {
            x: 392 + (index as i32) * (w + gap),
            y: self.content.y + 8,
            w,
            h: 40,
        }
    }
    pub fn br_slider_area_top(&self) -> i32 {
        self.content.y + 56
    }
    pub(super) fn br_slider_cell(&self, index: usize) -> Rect {
        let index = (index % Self::BR_SLIDER_COUNT) as i32;
        let rows = Self::BR_SLIDER_COUNT as i32;
        let top = self.br_slider_area_top();
        let bottom = self.synth_keys.y;
        let h = ((bottom - top) / rows).max(28);
        Rect {
            x: self.synth_sliders.x,
            y: top + index * h,
            w: self.synth_sliders.w,
            h,
        }
    }
    pub fn br_slider(&self, index: usize) -> Rect {
        self.br_slider_cell(index)
    }
    pub fn br_scope_rect(&self) -> Rect {
        let mut r = self.synth_scope;
        let top = self.br_slider_area_top();
        r.y = top;
        r.h = (self.synth_keys.y - top).max(120);
        r
    }
    pub(super) fn hit_br(&self, px: i32, py: i32) -> Hit {
        for i in 0..jambox_core::BR_PRESET_COUNT {
            if self.br_preset_button(i).contains(px, py) {
                return Hit::BrPreset(i);
            }
        }
        for i in 0..Self::BR_PAGE_COUNT {
            if self.br_page_button(i).contains(px, py) {
                return Hit::BrPage(i);
            }
        }
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        for index in 0..Self::BR_SLIDER_COUNT {
            if self.br_slider_cell(index).contains(px, py) {
                return Hit::BrSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        if self.br_scope_rect().contains(px, py) {
            return Hit::ScopeMode;
        }
        Hit::None
    }
}
