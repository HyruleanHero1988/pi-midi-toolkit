use super::*;

impl Layout {
    pub fn dj_browser(&self) -> BrowserLayout {
        BrowserLayout::new(self.dj_picker_rect())
    }
    pub(in crate::layout) fn dj_grid_top() -> i32 {
        SCREEN_H - 8 - Self::DJ_GRID_H
    }
    pub(in crate::layout) fn dj_slider_top() -> i32 {
        Self::dj_grid_top() - 8 - 2 * Self::DJ_SLIDER_H - 4
    }
    pub fn dj_deck_strip(&self, deck: usize) -> Rect {
        Rect {
            x: 16,
            y: Self::DJ_TOP + deck.min(1) as i32 * (Self::DJ_DECK_H + 4),
            w: SCREEN_W - 32,
            h: Self::DJ_DECK_H,
        }
    }
    pub fn dj_load_btn(&self, deck: usize) -> Rect {
        let strip = self.dj_deck_strip(deck);
        Rect {
            w: Self::DJ_LOAD_W,
            ..strip
        }
    }
    pub(in crate::layout) fn dj_info_area(&self, deck: usize) -> Rect {
        let strip = self.dj_deck_strip(deck);
        let x = strip.x + Self::DJ_LOAD_W + 8;
        Rect {
            x,
            y: strip.y,
            w: strip.x + strip.w - x,
            h: strip.h,
        }
    }
    pub fn dj_title_rect(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x,
            y: area.y + 2,
            w: area.w - Self::dj_bpm_w() - Self::DJ_TEMPO_W - 16,
            h: 20,
        }
    }
    pub fn dj_tempo_rect(&self, deck: usize) -> Rect {
        let bpm = self.dj_bpm_rect(deck);
        Rect {
            x: bpm.x - 8 - Self::DJ_TEMPO_W,
            w: Self::DJ_TEMPO_W,
            ..bpm
        }
    }
    pub fn dj_bpm_rect(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x + area.w - Self::dj_bpm_w(),
            y: area.y + 2,
            w: Self::dj_bpm_w(),
            h: 20,
        }
    }
    pub fn dj_overview_rect(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x,
            y: area.y + 26,
            w: area.w,
            h: 30,
        }
    }
    pub fn dj_scrub_zone(&self, deck: usize) -> Rect {
        let o = self.dj_overview_rect(deck);
        let title = self.dj_title_rect(deck);
        let line = self.dj_bottom_line(deck);
        let top = title.y + title.h + 1;
        Rect {
            x: o.x,
            y: top,
            w: o.w,
            h: line.y - 1 - top,
        }
    }
    pub fn dj_scrub_pos(&self, deck: usize, px: i32) -> f32 {
        let o = self.dj_overview_rect(deck);
        ((px - o.x) as f32 / o.w.max(1) as f32).clamp(0.0, 1.0)
    }
    pub(in crate::layout) fn dj_bottom_line(&self, deck: usize) -> Rect {
        let area = self.dj_info_area(deck);
        Rect {
            x: area.x,
            y: area.y + 60,
            w: area.w,
            h: 22,
        }
    }
    pub fn dj_beat_cell(&self, deck: usize, beat: usize) -> Rect {
        let line = self.dj_bottom_line(deck);
        Rect {
            x: line.x + beat as i32 * 26,
            y: line.y + 2,
            w: 22,
            h: line.h - 4,
        }
    }
    pub fn dj_time_rect(&self, deck: usize) -> Rect {
        let line = self.dj_bottom_line(deck);
        let x = self.dj_beat_cell(deck, 3).x + 22 + 12;
        Rect {
            x,
            y: line.y,
            w: self.dj_loop_chip(deck).x - 8 - x,
            h: line.h,
        }
    }
    pub fn dj_loop_chip(&self, deck: usize) -> Rect {
        let line = self.dj_bottom_line(deck);
        Rect {
            x: line.x + line.w - 128,
            y: line.y,
            w: 128,
            h: line.h,
        }
    }
    pub fn dj_slider(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4).min(1) as i32;
        let cw = (SCREEN_W - 32) / 4;
        Rect {
            x: 16 + col * cw + 2,
            y: Self::dj_slider_top() + row * (Self::DJ_SLIDER_H + 4),
            w: cw - 4,
            h: Self::DJ_SLIDER_H,
        }
    }
    pub fn dj_pad_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4).min(1) as i32;
        let cw = (SCREEN_W - 32) / 4;
        let rh = Self::DJ_GRID_H / 2;
        Rect {
            x: 16 + col * cw + 4,
            y: Self::dj_grid_top() + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }
    pub fn dj_picker_rect(&self) -> Rect {
        let top = Self::DJ_TOP;
        Rect {
            x: 16,
            y: top,
            w: SCREEN_W - 32,
            h: Self::dj_grid_top() - 4 - top,
        }
    }
    pub fn hit_dj(&self, px: i32, py: i32) -> Hit {
        for index in 0..8 {
            if self.dj_pad_cell(index).contains(px, py) {
                return Hit::DjPad(index);
            }
        }
        for index in 0..Self::DJ_SLIDER_COUNT {
            if self.dj_slider(index).contains(px, py) {
                return Hit::DjSlider(index);
            }
        }
        for deck in 0..2 {
            if self.dj_load_btn(deck).contains(px, py) {
                return Hit::DjLoad(deck as u8);
            }
            if self.dj_loop_chip(deck).contains(px, py) {
                return Hit::DjLoopChip(deck as u8);
            }
            if self.dj_scrub_zone(deck).contains(px, py) {
                return Hit::DjScrub(deck as u8);
            }
        }
        Hit::None
    }
    pub fn hit_dj_picker(&self, px: i32, py: i32) -> Hit {
        if let Some(hit) = self.dj_browser().hit(px, py, true) {
            return Hit::Browser(hit);
        }
        if self.dj_picker_rect().contains(px, py) {
            return Hit::None;
        }
        self.hit_dj(px, py)
    }
}
