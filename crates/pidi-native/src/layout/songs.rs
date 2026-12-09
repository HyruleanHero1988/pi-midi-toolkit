use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn song_viz_close() -> Rect {
        Rect {
            x: SCREEN_W - 108,
            y: 8,
            w: 96,
            h: 40,
        }
    }
    pub fn song_viz_play() -> Rect {
        Rect {
            x: SCREEN_W - 300,
            y: 8,
            w: 88,
            h: 40,
        }
    }
    pub fn song_viz_stop() -> Rect {
        Rect {
            x: SCREEN_W - 204,
            y: 8,
            w: 88,
            h: 40,
        }
    }
    pub fn song_viz_title() -> Rect {
        Rect {
            x: 16,
            y: 8,
            w: SCREEN_W - 328,
            h: 40,
        }
    }
    pub fn song_viz_overview() -> Rect {
        Rect {
            x: 8,
            y: 54,
            w: SCREEN_W - 16,
            h: 20,
        }
    }
    pub fn song_viz_keys_h() -> i32 {
        58
    }
    pub fn song_viz_keyboard() -> Rect {
        Rect {
            x: 8,
            y: SCREEN_H - 8 - Self::song_viz_keys_h(),
            w: SCREEN_W - 16,
            h: Self::song_viz_keys_h(),
        }
    }
    pub fn piano_roll_viewport() -> Rect {
        Rect {
            x: 8,
            y: 82,
            w: SCREEN_W - 16,
            h: SCREEN_H - 90,
        }
    }
    pub fn song_viz_fall(drum_cols: usize) -> Rect {
        let keys = Self::song_viz_keyboard();
        let drums = Self::song_viz_drums(drum_cols);
        let x = if drums.w > 0 {
            drums.x + drums.w + 4
        } else {
            8
        };
        Rect {
            x,
            y: 78,
            w: keys.x + keys.w - x,
            h: keys.y - 4 - 78,
        }
    }
    pub fn song_viz_piano(drum_cols: usize) -> Rect {
        let keys = Self::song_viz_keyboard();
        let drums = Self::song_viz_drum_pads(drum_cols);
        if drums.w <= 0 {
            return keys;
        }
        Rect {
            x: drums.x + drums.w + 4,
            y: keys.y,
            w: keys.x + keys.w - (drums.x + drums.w + 4),
            h: keys.h,
        }
    }
    pub fn song_viz_drums(drum_cols: usize) -> Rect {
        if drum_cols == 0 {
            return Rect {
                x: 8,
                y: 78,
                w: 0,
                h: 0,
            };
        }
        let keys = Self::song_viz_keyboard();
        let w = (8 + drum_cols as i32 * 22).min(200);
        Rect {
            x: 8,
            y: 78,
            w,
            h: keys.y - 4 - 78,
        }
    }
    pub fn song_viz_drum_pads(drum_cols: usize) -> Rect {
        let lane = Self::song_viz_drums(drum_cols);
        if lane.w <= 0 {
            return lane;
        }
        let keys = Self::song_viz_keyboard();
        Rect {
            x: lane.x,
            y: keys.y,
            w: lane.w,
            h: keys.h,
        }
    }
    pub fn song_browser(&self) -> BrowserLayout {
        BrowserLayout::new(self.song_list)
    }
    pub(super) fn hit_songs(&self, px: i32, py: i32) -> Hit {
        if self.song_play.contains(px, py) {
            return Hit::SongPlay;
        }
        if self.song_stop.contains(px, py) {
            return Hit::SongStop;
        }
        if self.song_loop.contains(px, py) {
            return Hit::SongLoop;
        }
        if self.song_delete.contains(px, py) {
            return Hit::SongDelete;
        }
        if self.song_bpm_up.contains(px, py) {
            return Hit::SongBpmUp;
        }
        if self.song_bpm_down.contains(px, py) {
            return Hit::SongBpmDown;
        }
        if self.song_viz.contains(px, py) {
            return Hit::SongViz;
        }
        if self.song_save_seq.contains(px, py) {
            return Hit::SongSaveSeq;
        }
        if self.song_out.contains(px, py) {
            return Hit::SongOut;
        }
        match self.song_browser().hit(px, py, false) {
            Some(hit) => Hit::Browser(hit),
            None => Hit::None,
        }
    }
    pub fn hit_song_viz(px: i32, py: i32) -> Hit {
        if Self::song_viz_close().contains(px, py) {
            return Hit::SongVizClose;
        }
        if Self::song_viz_play().contains(px, py) {
            return Hit::SongPlay;
        }
        if Self::song_viz_stop().contains(px, py) {
            return Hit::SongStop;
        }
        Hit::None
    }
}
