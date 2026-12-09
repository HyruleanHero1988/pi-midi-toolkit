use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn apply_kaoss_prog_favs(&mut self, show: bool) {
        // Fullscreen (or any layout with chrome cleared) owns these rects.
        if self.kaoss_prog.w == 0 {
            return;
        }
        let content_h = SCREEN_H - HUD_H - NAV_H;
        if show {
            self.kaoss = Rect {
                x: 8,
                y: HUD_H + 8,
                w: SCREEN_W - 16,
                h: content_h - 168,
            };
            self.kaoss_favs = Rect {
                x: 8,
                y: HUD_H + content_h - 156,
                w: SCREEN_W - 16,
                h: 36,
            };
        } else {
            self.kaoss = Rect {
                x: 8,
                y: HUD_H + 8,
                w: SCREEN_W - 16,
                h: content_h - 120,
            };
            self.kaoss_favs = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
        }
    }
    pub fn apply_kaoss_full(&mut self, full: bool) {
        let content_h = SCREEN_H - HUD_H - NAV_H;
        if full {
            // Fill the content area; FULL button hidden (exit via bottom-edge hold).
            self.kaoss = Rect {
                x: 8,
                y: HUD_H + 8,
                w: SCREEN_W - 16,
                h: content_h - 16,
            };
            self.drums = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.divisions = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_prog = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_favs = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_scale = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_key = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_oct_down = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_oct = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_oct_up = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_hold = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_fx_hold = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_punch_link = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_gate = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_bpm = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_show_all = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_viz = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_wipe_fx = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_channel = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_out = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_full = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
            self.kaoss_settings_btn = Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            };
        } else {
            *self = Self::new();
        }
    }
    pub fn kaoss_settings_content_h(&self) -> i32 {
        // Channel grid sits under the MIDI-channel label.
        Self::KAOSS_SET_CHANNEL_Y + 4 * 44 + 8
    }
    pub fn kaoss_settings_max_scroll(&self) -> i32 {
        (self.kaoss_settings_content_h() - self.content.h).max(0)
    }
    pub fn kaoss_settings_row(&self, y_off: i32, scroll: i32, h: i32) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + y_off - scroll,
            w: self.content.w - 16,
            h,
        }
    }
    pub fn kaoss_settings_half_row(&self, y_off: i32, scroll: i32, left: bool, h: i32) -> Rect {
        let full = self.kaoss_settings_row(y_off, scroll, h);
        let half_w = (full.w - 8) / 2;
        if left {
            Rect { w: half_w, ..full }
        } else {
            Rect {
                x: full.x + half_w + 8,
                w: half_w,
                y: full.y,
                h: full.h,
            }
        }
    }
    pub fn kaoss_settings_third_row(&self, y_off: i32, scroll: i32, index: usize, h: i32) -> Rect {
        let full = self.kaoss_settings_row(y_off, scroll, h);
        let third = (full.w - 16) / 3;
        let i = (index % 3) as i32;
        Rect {
            x: full.x + i * (third + 8),
            y: full.y,
            w: third,
            h: full.h,
        }
    }
    pub fn kaoss_settings_channel(&self, ch: usize, y_off: i32, scroll: i32) -> Rect {
        let cols = 4i32;
        let cell_w = (self.content.w - 16) / cols;
        let cell_h = 44;
        let col = (ch as i32) % cols;
        let row = (ch as i32) / cols;
        Rect {
            x: self.content.x + 8 + col * cell_w + 2,
            y: self.content.y + y_off - scroll + row * cell_h + 2,
            w: cell_w - 4,
            h: cell_h - 4,
        }
    }
    pub fn kaoss_color_pick_cell(&self, index: usize) -> Rect {
        let cols = 4i32;
        let n = crate::kaoss_viz::pad_color_count() as i32;
        let rows = ((n + cols - 1) / cols).max(1);
        let cell_w = (self.content.w - 16) / cols;
        let cell_h = ((self.content.h - 120) / rows).clamp(48, 72);
        let col = (index as i32) % cols;
        let row = (index as i32) / cols;
        Rect {
            x: self.content.x + 8 + col * cell_w + 2,
            y: self.content.y + 56 + row * cell_h + 2,
            w: cell_w - 4,
            h: cell_h - 4,
        }
    }
    pub fn kaoss_color_done(&self) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + self.content.h - 56,
            w: self.content.w - 16,
            h: 48,
        }
    }
    pub fn hit_kaoss_color_picker(&self, px: i32, py: i32) -> Hit {
        for i in 0..crate::kaoss_viz::pad_color_count() {
            if self.kaoss_color_pick_cell(i).contains(px, py) {
                return Hit::KaossColorPick(i);
            }
        }
        if self.kaoss_color_done().contains(px, py) {
            return Hit::KaossColorDone;
        }
        Hit::KaossColorDone
    }
    pub fn hit_kaoss_settings(&self, px: i32, py: i32, _scroll: i32) -> Hit {
        if self.content.contains(px, py) {
            Hit::ScrollArea(crate::scroll::ScrollKind::KaossSettings)
        } else {
            Hit::None
        }
    }
    pub fn kaoss_settings_control_at(&self, px: i32, py: i32, scroll: i32) -> Hit {
        if !self.content.contains(px, py) {
            return Hit::None;
        }
        if self
            .kaoss_settings_row(Self::KAOSS_SET_WIPE_Y, scroll, 48)
            .contains(px, py)
        {
            return Hit::KaossWipeFx;
        }
        for i in 0..3u8 {
            if self
                .kaoss_settings_third_row(Self::KAOSS_SET_FX_Y, scroll, i as usize, 48)
                .contains(px, py)
            {
                return Hit::KaossFxDest(i);
            }
        }
        if self
            .kaoss_settings_row(Self::KAOSS_SET_SHOW_ALL_Y, scroll, 48)
            .contains(px, py)
        {
            return Hit::KaossShowAll;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_AXES_Y, scroll, true, 48)
            .contains(px, py)
        {
            return Hit::KaossAxes;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_AXES_Y, scroll, false, 48)
            .contains(px, py)
        {
            return Hit::KaossGridLines;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_VIZ_Y, scroll, true, 48)
            .contains(px, py)
        {
            return Hit::KaossVizCells;
        }
        if self
            .kaoss_settings_half_row(Self::KAOSS_SET_VIZ_Y, scroll, false, 48)
            .contains(px, py)
        {
            return Hit::KaossVizGlow;
        }
        if self
            .kaoss_settings_row(Self::KAOSS_SET_COLOR_Y, scroll, 48)
            .contains(px, py)
        {
            return Hit::KaossColor;
        }
        let grid_row = self.kaoss_settings_row(Self::KAOSS_SET_GRID_Y, scroll, 48);
        let third = (grid_row.w - 16) / 3;
        let minus = Rect {
            x: grid_row.x,
            y: grid_row.y,
            w: third,
            h: grid_row.h,
        };
        let plus = Rect {
            x: grid_row.x + third * 2 + 16,
            y: grid_row.y,
            w: third,
            h: grid_row.h,
        };
        if minus.contains(px, py) {
            return Hit::KaossGridWidthDown;
        }
        if plus.contains(px, py) {
            return Hit::KaossGridWidthUp;
        }
        for i in 0..3 {
            let cell_w = (self.content.w - 16) / 3;
            let r = Rect {
                x: self.content.x + 8 + i * cell_w + 2,
                y: self.content.y + Self::KAOSS_SET_OUT_Y - scroll + 2,
                w: cell_w - 4,
                h: 44,
            };
            if r.contains(px, py) {
                return Hit::KaossOutPick(i as usize);
            }
        }
        for ch in 0..16 {
            if self
                .kaoss_settings_channel(ch, Self::KAOSS_SET_CHANNEL_Y, scroll)
                .contains(px, py)
            {
                return Hit::KaossChannelPick(ch as u8);
            }
        }
        Hit::None
    }
    pub fn kaoss_cell(&self, col: usize, row_from_bottom: usize) -> Rect {
        let cw = self.kaoss.w / 12;
        let ch = self.kaoss.h / 7;
        let row_from_top = 6 - row_from_bottom as i32;
        Rect {
            x: self.kaoss.x + col as i32 * cw,
            y: self.kaoss.y + row_from_top * ch,
            w: cw,
            h: ch,
        }
    }
    pub fn kaoss_punch_strip_w(&self) -> i32 {
        Self::KAOSS_PUNCH_STRIP_W.min(self.kaoss.w.max(1) / 4)
    }
    pub fn kaoss_punch_strip(&self) -> Rect {
        let w = self.kaoss_punch_strip_w();
        Rect {
            x: self.kaoss.x + self.kaoss.w - w,
            y: self.kaoss.y,
            w,
            h: self.kaoss.h,
        }
    }
    pub fn kaoss_overlay_rect(&self, punch_linked: bool) -> Rect {
        let inset = if punch_linked {
            self.kaoss_punch_strip_w()
        } else {
            0
        };
        Rect {
            x: self.kaoss.x,
            y: self.kaoss.y,
            w: (self.kaoss.w - inset).max(0),
            h: self.kaoss.h,
        }
    }
    pub fn in_kaoss_punch_strip(&self, px: i32, py: i32) -> bool {
        self.kaoss.w > 0 && self.kaoss_punch_strip().contains(px, py)
    }
    pub fn kaoss_punch_strip_amount(&self, py: i32) -> f32 {
        let strip = self.kaoss_punch_strip();
        if strip.h <= 1 {
            return 0.0;
        }
        let t = (py - strip.y) as f32 / strip.h as f32;
        (1.0 - t).clamp(0.0, 1.0)
    }
    pub fn kaoss_bpm_nudge_btn(&self, negative: bool, step: i32) -> Rect {
        let row = match step {
            10 => 0,
            5 => 1,
            _ => 2,
        };
        let col = if negative { 0 } else { 1 };
        let value = self.kaoss_bpm_value_btn();
        let gap = 12;
        let row_h = 56;
        let row_gap = 10;
        let w = (self.content.w - 32 - gap) / 2;
        let y0 = value.y + value.h + 16;
        Rect {
            x: self.content.x + 16 + col * (w + gap),
            y: y0 + row * (row_h + row_gap),
            w,
            h: row_h,
        }
    }
    pub fn kaoss_bpm_value_btn(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 48,
            w: self.content.w - 32,
            h: 72,
        }
    }
    pub fn kaoss_bpm_done_btn(&self) -> Rect {
        let last = self.kaoss_bpm_nudge_btn(false, 1);
        Rect {
            x: self.content.x + 16,
            y: last.y + last.h + 16,
            w: self.content.w - 32,
            h: 56,
        }
    }
    pub fn kaoss_bpm_numpad_display(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 28,
            w: self.content.w - 32,
            h: 56,
        }
    }
    pub fn kaoss_bpm_numpad_key(&self, index: usize) -> Rect {
        let c = self.content;
        let gap = 8;
        let key_h = 52;
        let top = self.kaoss_bpm_numpad_display().y + self.kaoss_bpm_numpad_display().h + 12;
        if index >= 12 {
            return Rect {
                x: c.x + 16,
                y: top + 4 * (key_h + gap),
                w: c.w - 32,
                h: key_h,
            };
        }
        let col = (index % 3) as i32;
        let row = (index / 3) as i32;
        let key_w = (c.w - 32 - gap * 2) / 3;
        Rect {
            x: c.x + 16 + col * (key_w + gap),
            y: top + row * (key_h + gap),
            w: key_w,
            h: key_h,
        }
    }
    pub fn hit_kaoss_bpm(&self, px: i32, py: i32, numpad: bool) -> Hit {
        if numpad {
            if self.kaoss_bpm_numpad_key(12).contains(px, py) {
                return Hit::KaossBpmCancel;
            }
            if self.kaoss_bpm_numpad_key(9).contains(px, py) {
                return Hit::KaossBpmBackspace;
            }
            if self.kaoss_bpm_numpad_key(11).contains(px, py) {
                return Hit::KaossBpmOk;
            }
            if self.kaoss_bpm_numpad_key(10).contains(px, py) {
                return Hit::KaossBpmDigit(0);
            }
            for index in 0..9 {
                if self.kaoss_bpm_numpad_key(index).contains(px, py) {
                    return Hit::KaossBpmDigit((index as u8) + 1);
                }
            }
            return Hit::None;
        }
        if self.kaoss_bpm_done_btn().contains(px, py) {
            return Hit::KaossBpmDone;
        }
        if self.kaoss_bpm_value_btn().contains(px, py) {
            return Hit::KaossBpmValue;
        }
        for (negative, step, hit) in [
            (true, 10, Hit::KaossBpmDown10),
            (false, 10, Hit::KaossBpmUp10),
            (true, 5, Hit::KaossBpmDown5),
            (false, 5, Hit::KaossBpmUp5),
            (true, 1, Hit::KaossBpmDown),
            (false, 1, Hit::KaossBpmUp),
        ] {
            if self.kaoss_bpm_nudge_btn(negative, step).contains(px, py) {
                return hit;
            }
        }
        Hit::None
    }
    pub fn kaoss_fav_cell(&self, index: usize) -> Rect {
        let n = crate::kaoss_ui::KAOSS_FAV_SLOTS.max(1) as i32;
        let gap = 4;
        let cell_w = (self.kaoss_favs.w - gap * (n - 1)).max(1) / n;
        let i = (index as i32) % n;
        Rect {
            x: self.kaoss_favs.x + i * (cell_w + gap),
            y: self.kaoss_favs.y,
            w: cell_w,
            h: self.kaoss_favs.h,
        }
    }
    pub(super) fn hit_kaoss(&self, px: i32, py: i32) -> Hit {
        if self.kaoss_prog.contains(px, py) {
            return Hit::KaossProg;
        }
        if self.kaoss_favs.w > 0 {
            for i in 0..crate::kaoss_ui::KAOSS_FAV_SLOTS {
                if self.kaoss_fav_cell(i).contains(px, py) {
                    return Hit::KaossFav(i as u8);
                }
            }
        }
        if self.kaoss_scale.contains(px, py) {
            return Hit::KaossScale;
        }
        if self.kaoss_key.contains(px, py) {
            return Hit::KaossKey;
        }
        if self.kaoss_oct_down.contains(px, py) {
            return Hit::KaossOctDown;
        }
        if self.kaoss_oct.contains(px, py) {
            return Hit::KaossOct;
        }
        if self.kaoss_oct_up.contains(px, py) {
            return Hit::KaossOctUp;
        }
        if self.kaoss_hold.contains(px, py) {
            return Hit::KaossHold;
        }
        if self.kaoss_fx_hold.w > 0 && self.kaoss_fx_hold.contains(px, py) {
            return Hit::KaossFxHold;
        }
        if self.kaoss_gate.contains(px, py) {
            return Hit::KaossGate;
        }
        if self.kaoss_bpm.w > 0 && self.kaoss_bpm.contains(px, py) {
            return Hit::KaossBpm;
        }
        if self.kaoss_settings_btn.w > 0 && self.kaoss_settings_btn.contains(px, py) {
            return Hit::KaossSettings;
        }
        if self.kaoss_punch_link.w > 0 && self.kaoss_punch_link.contains(px, py) {
            return Hit::KaossPunchLink;
        }
        if self.kaoss_full.contains(px, py) {
            return Hit::KaossFull;
        }
        if self.kaoss.contains(px, py) {
            let (x, y) = self.kaoss.pad_xy(px, py);
            return Hit::Kaoss { x, y };
        }
        if self.drums.contains(px, py) && self.drums.w > 0 {
            for index in 0..16 {
                if self.drum_cell(index).contains(px, py) {
                    return Hit::Drum {
                        index,
                        note: 36 + index as u8,
                    };
                }
            }
            return Hit::None;
        }
        if self.divisions.contains(px, py) && self.divisions.w > 0 {
            for index in 0..4 {
                if self.division_cell(index).contains(px, py) {
                    return Hit::Division(index);
                }
            }
        }
        Hit::None
    }
    pub fn hit_kaoss_picker(
        &self,
        kind: crate::kaoss_ui::KaossPicker,
        px: i32,
        py: i32,
        show_all: bool,
        filter: crate::kaoss_ui::KaossProgramFilter,
    ) -> Hit {
        if matches!(kind, crate::kaoss_ui::KaossPicker::Program) {
            if let Some(hit) = self.hit_kaoss_prog_filter(px, py) {
                return hit;
            }
        }
        let n = crate::kaoss_ui::picker_count(kind, show_all, filter);
        for index in 0..n {
            if crate::kaoss_ui::picker_cell(self.kaoss, kind, index, show_all, filter)
                .contains(px, py)
            {
                return Hit::KaossPicker(index);
            }
        }
        // Tap outside the pad closes the picker.
        Hit::KaossPickerClose
    }
    pub fn kaoss_prog_filter_bar(&self) -> Rect {
        Rect {
            x: self.kaoss.x + 4,
            y: self.kaoss.y + 2,
            w: (self.kaoss.w - 8).max(1),
            h: Self::KAOSS_PROG_FILTER_H,
        }
    }
    pub fn kaoss_prog_filter_chip(&self, index: usize) -> Rect {
        let bar = self.kaoss_prog_filter_bar();
        let n = crate::kaoss_ui::KaossProgramFilter::ALL.len() as i32;
        let cw = (bar.w / n).max(1);
        let i = (index as i32).clamp(0, n - 1);
        Rect {
            x: bar.x + i * cw + 1,
            y: bar.y + 2,
            w: cw - 2,
            h: bar.h - 4,
        }
    }
    pub fn hit_kaoss_prog_filter(&self, px: i32, py: i32) -> Option<Hit> {
        if !self.kaoss_prog_filter_bar().contains(px, py) {
            return None;
        }
        for (i, filter) in crate::kaoss_ui::KaossProgramFilter::ALL.iter().enumerate() {
            if self.kaoss_prog_filter_chip(i).contains(px, py) {
                return Some(Hit::KaossProgFilter(*filter));
            }
        }
        None
    }
    pub fn kaoss_picker_grid(
        &self,
        kind: crate::kaoss_ui::KaossPicker,
        item_count: usize,
        show_all: bool,
    ) -> crate::scroll::GridScroll {
        let cols = match kind {
            crate::kaoss_ui::KaossPicker::Key
            | crate::kaoss_ui::KaossPicker::Octave
            | crate::kaoss_ui::KaossPicker::Gate => 4,
            crate::kaoss_ui::KaossPicker::Program => 3,
            crate::kaoss_ui::KaossPicker::Scale => 4,
        };
        let _ = show_all;
        let mut viewport = self.kaoss;
        // Program picker: filter chips + hint. Other pickers: hint only.
        let top = if matches!(kind, crate::kaoss_ui::KaossPicker::Program) {
            Self::KAOSS_PROG_FILTER_H + Self::KAOSS_PICKER_HINT_H + 4
        } else {
            22
        };
        viewport.y += top;
        viewport.h = (viewport.h - top).max(1);
        crate::scroll::GridScroll {
            cols,
            cell_h: 52,
            item_count,
            viewport,
            top_inset: 0,
        }
    }
}
