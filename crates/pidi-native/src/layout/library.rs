use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn library_browser(&self) -> BrowserLayout {
        BrowserLayout::new(self.library_list_rect())
    }
    pub fn library_list_rect(&self) -> Rect {
        let content_h = SCREEN_H - HUD_H - NAV_H;
        let grid_block = Self::LIBRARY_GRID_H + 16;
        Rect {
            x: 16,
            y: HUD_H + 8,
            w: SCREEN_W - 32,
            h: (content_h - grid_block - 16).max(120),
        }
    }
    pub fn library_btn_cell(&self, index: usize) -> Rect {
        let list = self.library_list_rect();
        let grid_y = list.y + list.h + 8;
        let grid_w = SCREEN_W - 32;
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let cw = grid_w / 4;
        let rh = Self::LIBRARY_GRID_H / 2;
        Rect {
            x: 16 + col * cw + 4,
            y: grid_y + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }
    pub fn hit_library(&self, px: i32, py: i32) -> Hit {
        for index in 0..8 {
            if self.library_btn_cell(index).contains(px, py) {
                return Hit::LibraryBtn(index);
            }
        }
        match self.library_browser().hit(px, py, false) {
            Some(hit) => Hit::Browser(hit),
            None => Hit::None,
        }
    }
}
