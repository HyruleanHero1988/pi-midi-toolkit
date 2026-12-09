use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn home_grid(&self) -> crate::scroll::GridScroll {
        self.home_grid_for(HOME_TILES.len())
    }
    pub fn home_grid_for(&self, item_count: usize) -> crate::scroll::GridScroll {
        const COLS: usize = 5;
        const VISIBLE_ROWS: i32 = 3;
        let gh = (self.content.h - 40) / VISIBLE_ROWS;
        crate::scroll::GridScroll {
            cols: COLS,
            cell_h: gh,
            item_count,
            // Full content viewport so tiles remain hittable after the header scrolls away.
            viewport: Rect {
                x: self.content.x + 12,
                y: self.content.y,
                w: self.content.w - 24,
                h: self.content.h,
            },
            top_inset: Self::HOME_HEADER_H,
        }
    }
    pub fn home_max_scroll(&self, item_count: usize) -> i32 {
        self.home_grid_for(item_count).max_scroll()
    }
    pub fn home_row_h(&self) -> i32 {
        (self.content.h - 40) / 3
    }
    pub fn home_tile(&self, index: usize, scroll_y: i32) -> Rect {
        self.home_grid().cell_rect(index, scroll_y)
    }
    pub fn home_edit_btn(&self, scroll_y: i32) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 148,
            y: self.content.y + 4 - scroll_y,
            w: 136,
            h: 28,
        }
    }
    pub fn home_title_y(&self, scroll_y: i32) -> i32 {
        self.content.y + 10 - scroll_y
    }
    pub(super) fn hit_home(&self, px: i32, py: i32, scroll_y: i32) -> Hit {
        // Press is owned by the scroll engine (including over EDIT / tiles);
        // this path remains for layout.hit callers that pass scroll.
        if self.content.contains(px, py) {
            let edit = self.home_edit_btn(scroll_y);
            if edit.intersects(self.content) && edit.contains(px, py) {
                return Hit::HomeEdit;
            }
            let grid = self.home_grid();
            if let Some(index) = grid.index_at(px, py, scroll_y) {
                return Hit::HomeTile(HOME_TILES[index].0);
            }
            return Hit::ScrollArea(crate::scroll::ScrollKind::Home);
        }
        Hit::None
    }
}
