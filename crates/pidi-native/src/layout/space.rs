use super::*;

impl Layout {
    pub(in crate::layout) fn space_bottom(&self) -> i32 {
        if self.show_on_screen_keys {
            self.synth_keys.y - 6
        } else {
            self.synth_play_bottom() - 4
        }
    }
    pub fn space_pad_rect(&self) -> Rect {
        let top = self.synth_oct_down.y + self.synth_oct_down.h + 4;
        let x = self.synth_scope.x;
        Rect {
            x,
            y: top,
            w: SCREEN_W - 12 - x,
            h: (self.space_bottom() - top).max(120),
        }
    }
    pub fn space_pad_circle(&self) -> (i32, i32, i32) {
        let pad = self.space_pad_rect();
        let radius = (pad.w.min(pad.h - 2 * Self::SPACE_CAPTION_H) / 2 - 2).max(24);
        (pad.x + pad.w / 2, pad.y + pad.h / 2, radius)
    }
    pub(in crate::layout) fn space_slider_cell(&self, index: usize) -> Rect {
        let index = (index % Self::SPACE_SLIDER_COUNT) as i32;
        let rows = Self::SPACE_SLIDER_COUNT as i32;
        let top = self.content.y + 8;
        let pitch = (self.space_bottom() - top + Self::SPACE_ROW_GAP) / rows;
        let x = 16;
        Rect {
            x,
            y: top + index * pitch,
            w: self.synth_scope.x - 12 - x,
            h: pitch - Self::SPACE_ROW_GAP,
        }
    }
    pub fn space_slider(&self, index: usize) -> Rect {
        self.space_slider_cell(index)
    }
    pub(super) fn hit_space(&self, px: i32, py: i32) -> Hit {
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        for index in 0..Self::SPACE_SLIDER_COUNT {
            if self.space_slider_cell(index).contains(px, py) {
                return Hit::SpaceSlider(index);
            }
        }
        if self.space_pad_rect().contains(px, py) {
            return Hit::SpacePad;
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        Hit::None
    }
}
