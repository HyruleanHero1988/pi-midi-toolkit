use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn map_channel_done(&self) -> Rect {
        Rect {
            x: 16,
            y: HUD_H + 8,
            w: 148,
            h: 40,
        }
    }
    pub fn map_channel_clear(&self) -> Rect {
        Rect {
            x: 172,
            y: HUD_H + 8,
            w: 148,
            h: 40,
        }
    }
    pub fn map_channel_grid(&self) -> Rect {
        Rect {
            x: 12,
            y: HUD_H + 56,
            w: SCREEN_W - 24,
            h: SCREEN_H - HUD_H - 64,
        }
    }
    pub fn map_channel_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let grid = self.map_channel_grid();
        let gw = grid.w / 4;
        let gh = grid.h / 4;
        Rect {
            x: grid.x + col * gw + 4,
            y: grid.y + row * gh + 4,
            w: gw - 8,
            h: gh - 8,
        }
    }
    pub(super) fn hit_map_channels(&self, px: i32, py: i32) -> Hit {
        if self.map_channel_done().contains(px, py) {
            return Hit::MapChannelDone;
        }
        if self.map_channel_clear().contains(px, py) {
            return Hit::MapChannelClear;
        }
        for index in 0..16 {
            if self.map_channel_cell(index).contains(px, py) {
                return Hit::MapChannel(index as u8);
            }
        }
        Hit::None
    }
    pub fn map_in_row(&self, index: usize) -> Rect {
        Rect {
            x: 16,
            y: HUD_H + 190 + (index as i32) * 36,
            w: 384,
            h: 34,
        }
    }
    pub fn map_out_row(&self, index: usize) -> Rect {
        Rect {
            x: 408,
            y: HUD_H + 190 + (index as i32) * 36,
            w: 376,
            h: 34,
        }
    }
    pub(super) fn hit_map(&self, px: i32, py: i32) -> Hit {
        if self.map_in.contains(px, py) {
            return Hit::MapIn;
        }
        if self.map_out.contains(px, py) {
            return Hit::MapOut;
        }
        if self.map_test.contains(px, py) {
            return Hit::MapTest;
        }
        if self.map_thru_on.contains(px, py) {
            return Hit::MapThruOn;
        }
        if self.map_thru_off.contains(px, py) {
            return Hit::MapThruOff;
        }
        if self.map_refresh.contains(px, py) {
            return Hit::MapRefresh;
        }
        for index in 0..Self::MAP_PORT_ROWS {
            if self.map_in_row(index).contains(px, py) {
                return Hit::MapInRow(index);
            }
            if self.map_out_row(index).contains(px, py) {
                return Hit::MapOutRow(index);
            }
        }
        Hit::None
    }
}
