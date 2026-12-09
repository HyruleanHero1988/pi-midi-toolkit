use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn chords_tool(&self, index: usize) -> Rect {
        let n = 5i32;
        let w = self.chords_toolbar.w / n;
        Rect {
            x: self.chords_toolbar.x + (index as i32) * w + 3,
            y: self.chords_toolbar.y,
            w: w - 6,
            h: self.chords_toolbar.h,
        }
    }
    pub fn chords_button(&self, col: usize, row: usize) -> Rect {
        let gw = self.chords_grid.w / 12;
        let gh = self.chords_grid.h / 3;
        Rect {
            x: self.chords_grid.x + (col as i32) * gw + 1,
            y: self.chords_grid.y + (row as i32) * gh + 1,
            w: gw - 2,
            h: gh - 2,
        }
    }
    pub fn chords_root_label(&self, col: usize) -> Rect {
        let gw = self.chords_root_strip.w / 12;
        Rect {
            x: self.chords_root_strip.x + (col as i32) * gw + 1,
            y: self.chords_root_strip.y,
            w: gw - 2,
            h: self.chords_root_strip.h,
        }
    }
    pub fn chords_strum_play(&self) -> Rect {
        Rect {
            x: self.chords_strum.x,
            y: self.chords_strum.y + 52,
            w: self.chords_strum.w,
            h: (self.chords_strum.h - 52).max(1),
        }
    }
    pub fn chords_strum_touch(&self, px: i32) -> f32 {
        let play = self.chords_strum_play();
        crate::chords::strum_pos_from_play_px(play.x, play.w, px)
    }
    pub fn chords_oct_down(&self) -> Rect {
        Rect {
            x: self.chords_strum.x + 8,
            y: self.chords_strum.y + 8,
            w: 44,
            h: 36,
        }
    }
    pub fn chords_oct_label(&self) -> Rect {
        Rect {
            x: self.chords_strum.x + 56,
            y: self.chords_strum.y + 8,
            w: self.chords_strum.w - 112,
            h: 36,
        }
    }
    pub fn chords_oct_up(&self) -> Rect {
        Rect {
            x: self.chords_strum.x + self.chords_strum.w - 52,
            y: self.chords_strum.y + 8,
            w: 44,
            h: 36,
        }
    }
    pub fn chords_palette_slot(&self, slot: usize) -> Rect {
        let col = (slot % 4) as i32;
        let row = (slot / 4) as i32;
        let header = 20;
        let w = self.chords_palette.w / 4;
        let h = (self.chords_palette.h - header) / 2;
        Rect {
            x: self.chords_palette.x + col * w + 3,
            y: self.chords_palette.y + header + row * h + 2,
            w: w - 6,
            h: h - 4,
        }
    }
    pub fn chords_overlay_cell(&self, index: usize, count: usize) -> Rect {
        let cols = 4i32;
        let rows = ((count as i32) + cols - 1) / cols;
        let gw = (self.content.w - 24) / cols;
        let gh = ((self.content.h - 80) / rows.max(1)).min(88);
        let col = (index as i32) % cols;
        let row = (index as i32) / cols;
        Rect {
            x: self.content.x + 12 + col * gw + 4,
            y: self.content.y + 52 + row * gh + 4,
            w: gw - 8,
            h: gh - 8,
        }
    }
    pub fn chords_overlay_close(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 120,
            y: self.content.y + 8,
            w: 108,
            h: 40,
        }
    }
    pub(super) fn hit_chords(&self, px: i32, py: i32) -> Hit {
        if self.chords_tool(0).contains(px, py) {
            return Hit::ChordsOut;
        }
        if self.chords_tool(1).contains(px, py) {
            return Hit::ChordsHold;
        }
        if self.chords_tool(2).contains(px, py) {
            return Hit::ChordsKey;
        }
        if self.chords_tool(3).contains(px, py) {
            return Hit::ChordsChanges;
        }
        if self.chords_tool(4).contains(px, py) {
            return Hit::ChordsArm;
        }
        if self.chords_oct_down().contains(px, py) {
            return Hit::ChordsOctDown;
        }
        if self.chords_oct_up().contains(px, py) {
            return Hit::ChordsOctUp;
        }
        for slot in 0..8 {
            if self.chords_palette_slot(slot).contains(px, py) {
                return Hit::ChordsPalette { slot };
            }
        }
        // Octave label and other STRUM chrome have no tap action — they stay
        // in the plate so a left→right swipe can start on the header.
        if self.chords_strum.contains(px, py) {
            let y = self.chords_strum_touch(px);
            return Hit::ChordsStrum { y };
        }
        for row in 0..3 {
            for col in 0..12 {
                if self.chords_button(col, row).contains(px, py) {
                    return Hit::ChordsButton { col, row };
                }
            }
        }
        Hit::None
    }
}
