use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn eng_mono(&self) -> Rect {
        let oct = self.synth_oct_up;
        Rect {
            x: oct.x + oct.w + 8,
            y: oct.y,
            w: 64,
            h: oct.h,
        }
    }
    pub(super) fn hit_eng(&self, px: i32, py: i32) -> Hit {
        if self.br_preset_button(0).contains(px, py) {
            return Hit::EngPrev;
        }
        if self.br_preset_button(1).contains(px, py) {
            return Hit::EngNext;
        }
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        if self.eng_mono().contains(px, py) {
            return Hit::EngMono;
        }
        for index in 0..Self::ENG_SLIDER_COUNT {
            if self.br_slider_cell(index).contains(px, py) {
                return Hit::EngSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        Hit::None
    }
}
