use super::*;

impl Layout {
    pub(super) fn synth_play_bottom(&self) -> i32 {
        self.synth_keys.y + self.synth_keys.h
    }
    pub fn synth_play_h(&self) -> i32 {
        if self.show_on_screen_keys {
            self.synth_sliders.h
        } else {
            (self.synth_play_bottom() - self.synth_sliders.y).max(self.synth_sliders.h)
        }
    }
    pub fn synth_scope_rect(&self) -> Rect {
        let mut r = self.synth_scope;
        r.h = self.synth_play_h();
        r
    }
    pub(in crate::layout) fn synth_slider_cell(&self, index: usize) -> Rect {
        let index = (index % Self::SYNTH_SLIDER_COUNT) as i32;
        let rows = Self::SYNTH_SLIDER_COUNT as i32;
        let h = self.synth_play_h() / rows;
        Rect {
            x: self.synth_sliders.x,
            y: self.synth_sliders.y + index * h,
            w: self.synth_sliders.w,
            h,
        }
    }
    pub fn synth_slider(&self, index: usize) -> Rect {
        self.synth_slider_cell(index)
    }
    pub fn synth_macro_cell(&self, index: usize) -> Rect {
        let n = 4i32;
        let w = self.kit_macros.w / n;
        Rect {
            x: self.kit_macros.x + (index as i32) * w + 4,
            y: self.kit_macros.y + 2,
            w: w - 8,
            h: self.kit_macros.h - 4,
        }
    }
    pub fn synth_keyboard_white_rect(&self, index: usize) -> Rect {
        let i = index.min(Self::SYNTH_WHITE_COUNT - 1) as i32;
        let w = self.synth_keys.w / Self::SYNTH_WHITE_COUNT as i32;
        Rect {
            x: self.synth_keys.x + i * w + 1,
            y: self.synth_keys.y + 2,
            w: w - 2,
            h: self.synth_keys.h - 4,
        }
    }
    pub fn synth_keyboard_black_rect(&self, index: usize) -> Rect {
        let w = self.synth_keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let bw = (w * 3) / 5;
        let bh = (self.synth_keys.h * 58) / 100;
        let (white_idx, _): (i32, u8) = match index {
            0 => (0, 61),
            1 => (1, 63),
            2 => (3, 66),
            3 => (4, 68),
            _ => (5, 70),
        };
        Rect {
            x: self.synth_keys.x + (white_idx + 1) * w - bw / 2,
            y: self.synth_keys.y + 2,
            w: bw,
            h: bh,
        }
    }
    pub fn synth_keyboard_note_at(&self, px: i32, py: i32) -> Option<u8> {
        if !self.show_on_screen_keys || !self.synth_keys.contains(px, py) {
            return None;
        }
        const BLACKS: [(usize, u8); 5] = [(0, 61), (1, 63), (2, 66), (3, 68), (4, 70)];
        for (i, note) in BLACKS {
            if self.synth_keyboard_black_rect(i).contains(px, py) {
                return Some(note);
            }
        }
        let w = self.synth_keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let rel = px - self.synth_keys.x;
        if rel < 0 {
            return None;
        }
        let white = (rel / w.max(1)).clamp(0, Self::SYNTH_WHITE_COUNT as i32 - 1) as usize;
        const WHITE_NOTES: [u8; 7] = [60, 62, 64, 65, 67, 69, 71];
        Some(WHITE_NOTES[white])
    }
    pub(super) fn hit_synth(&self, px: i32, py: i32) -> Hit {
        if self.synth_wave_a.contains(px, py) {
            return Hit::SynthWaveA;
        }
        if self.synth_wave_b.contains(px, py) {
            return Hit::SynthWaveB;
        }
        if self.synth_swap.contains(px, py) {
            return Hit::SynthSwap;
        }
        if self.synth_save_as.contains(px, py) {
            return Hit::SynthSaveAs;
        }
        if self.synth_vib.contains(px, py) {
            return Hit::SynthVib;
        }
        if self.synth_oct_down.contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.synth_oct_up.contains(px, py) {
            return Hit::SynthOctUp;
        }
        for index in 0..Self::SYNTH_SLIDER_COUNT {
            if self.synth_slider_cell(index).contains(px, py) {
                return Hit::SynthSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        if self.synth_scope_rect().contains(px, py) {
            return Hit::ScopeMode;
        }
        Hit::None
    }
    pub fn hit_synth_overlay(&self, px: i32, py: i32, vib_open: bool, morph_open: bool) -> Hit {
        if vib_open {
            return self.hit_synth_vib(px, py);
        }
        if self.synth_pick_done.contains(px, py) {
            return Hit::SynthPickDone;
        }
        if self.synth_pick_save_as.contains(px, py) {
            return Hit::SynthSaveAs;
        }
        if morph_open && self.synth_pick_grid.contains(px, py) {
            return Hit::ScrollArea(crate::scroll::ScrollKind::SynthMorphPick);
        }
        Hit::None
    }
    pub fn hit_synth_picker(&self, px: i32, py: i32, vib_open: bool, morph_open: bool) -> Hit {
        self.hit_synth_overlay(px, py, vib_open, morph_open)
    }
    pub fn synth_vib_always(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 16,
            w: self.content.w - 32,
            h: 72,
        }
    }
    pub(in crate::layout) fn synth_vib_pair_row(&self, y_off: i32) -> (Rect, Rect, Rect) {
        let full = Rect {
            x: self.content.x + 16,
            y: self.content.y + y_off,
            w: self.content.w - 32,
            h: 72,
        };
        let third = (full.w - 16) / 3;
        let left = Rect {
            x: full.x,
            y: full.y,
            w: third,
            h: full.h,
        };
        let mid = Rect {
            x: full.x + third + 8,
            y: full.y,
            w: third,
            h: full.h,
        };
        let right = Rect {
            x: full.x + 2 * (third + 8),
            y: full.y,
            w: third,
            h: full.h,
        };
        (left, mid, right)
    }
    pub fn synth_vib_depth_down(&self) -> Rect {
        self.synth_vib_pair_row(108).0
    }
    pub fn synth_vib_depth_label(&self) -> Rect {
        self.synth_vib_pair_row(108).1
    }
    pub fn synth_vib_depth_up(&self) -> Rect {
        self.synth_vib_pair_row(108).2
    }
    pub fn synth_vib_rate_down(&self) -> Rect {
        self.synth_vib_pair_row(200).0
    }
    pub fn synth_vib_rate_label(&self) -> Rect {
        self.synth_vib_pair_row(200).1
    }
    pub fn synth_vib_rate_up(&self) -> Rect {
        self.synth_vib_pair_row(200).2
    }
    pub fn hit_synth_vib(&self, px: i32, py: i32) -> Hit {
        if self.synth_vib_always().contains(px, py) {
            return Hit::SynthVibAlways;
        }
        if self.synth_vib_depth_down().contains(px, py) {
            return Hit::SynthVibDepthDown;
        }
        if self.synth_vib_depth_up().contains(px, py) {
            return Hit::SynthVibDepthUp;
        }
        if self.synth_vib_rate_down().contains(px, py) {
            return Hit::SynthVibRateDown;
        }
        if self.synth_vib_rate_up().contains(px, py) {
            return Hit::SynthVibRateUp;
        }
        if self.synth_pick_done.contains(px, py) {
            return Hit::SynthPickDone;
        }
        Hit::None
    }
    pub fn synth_voice_grid(&self, item_count: usize) -> crate::scroll::GridScroll {
        crate::scroll::GridScroll {
            cols: if item_count > 8 { 4 } else { 3 },
            cell_h: 52,
            item_count,
            viewport: self.synth_pick_grid,
            top_inset: 0,
        }
    }
    pub fn synth_pick_cell(&self, index: usize, scroll_y: i32, item_count: usize) -> Rect {
        self.synth_voice_grid(item_count).cell_rect(index, scroll_y)
    }
}
