use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn log_list_scroll(&self, item_count: usize) -> crate::scroll::ListScroll {
        crate::scroll::ListScroll {
            row_h: 18,
            item_count,
            visible_rows: 10,
        }
    }
    pub fn effects_edit_btn(&self, index: usize) -> Rect {
        let cell = self.settings_fx_insert_cell(index % Self::FX_INSERT_COUNT);
        Rect {
            x: cell.x + cell.w - Self::EFFECTS_EDIT_W,
            y: cell.y + 2,
            w: Self::EFFECTS_EDIT_W - 4,
            h: (cell.h - 4).max(8),
        }
    }
    pub fn effects_detail_slider(&self, param_index: usize) -> Rect {
        let top = HUD_H + 72;
        let row_h = 64;
        Rect {
            x: 24,
            y: top + (param_index as i32) * row_h,
            w: SCREEN_W - 48,
            h: 48,
        }
    }
    pub fn effects_edit_close(&self) -> Rect {
        Rect {
            x: SCREEN_W - 24 - 160,
            y: SCREEN_H - 64,
            w: 160,
            h: 48,
        }
    }
    pub fn punch_tool(&self, index: i32) -> Rect {
        let w = 92;
        let gap = 5;
        // FX page is punch-only — tools span the full content width.
        Rect {
            x: 16 + index * (w + gap),
            y: HUD_H + 8,
            w,
            h: 40,
        }
    }
    pub fn punch_clear(&self) -> Rect {
        self.punch_tool(4)
    }
    pub fn punch_lock(&self) -> Rect {
        self.punch_tool(0)
    }
    pub fn punch_source(&self) -> Rect {
        self.punch_tool(1)
    }
    pub fn punch_pads(&self) -> Rect {
        self.punch_tool(2)
    }
    pub fn punch_set(&self) -> Rect {
        self.punch_tool(3)
    }
    pub fn punch_prio(&self) -> Rect {
        Rect {
            x: 40,
            y: HUD_H + 130,
            w: 220,
            h: 72,
        }
    }
    pub fn punch_rpt_mode(&self) -> Rect {
        Rect {
            x: 280,
            y: HUD_H + 130,
            w: 220,
            h: 72,
        }
    }
    pub fn punch_grid_mode(&self) -> Rect {
        Rect {
            x: 520,
            y: HUD_H + 130,
            w: 220,
            h: 72,
        }
    }
    pub fn punch_aftertouch(&self) -> Rect {
        Rect {
            x: 40,
            y: HUD_H + 230,
            w: 220,
            h: 56,
        }
    }
    pub fn punch_dry(&self) -> Rect {
        Rect {
            x: 280,
            y: HUD_H + 230,
            w: 160,
            h: 56,
        }
    }
    pub fn punch_settings_close(&self) -> Rect {
        Rect {
            x: 460,
            y: HUD_H + 230,
            w: 160,
            h: 56,
        }
    }
    pub fn punch_pad_cell(&self, index: usize) -> Rect {
        let i = (index % Self::PUNCH_PAD_COUNT) as i32;
        let col = i % 4;
        let row = i / 4;
        // Full-width punch grid (insert rack lives on EFFECTS now).
        let left = 16;
        let top = HUD_H + 60;
        let area_w = SCREEN_W - 16 - left;
        let area_h = 340;
        let cw = area_w / 4;
        let rh = area_h / 2;
        Rect {
            x: left + col * cw + 4,
            y: top + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }
    pub fn punch_pad_track(&self, index: usize) -> Rect {
        let cell = self.punch_pad_cell(index);
        Rect {
            x: cell.x + 6,
            y: cell.y + 22,
            w: cell.w - 12,
            h: cell.h - 28,
        }
    }
    pub fn punch_y_for_amount(&self, index: usize, amount: f32) -> f32 {
        let track = self.punch_pad_track(index);
        track.y as f32 + track.h as f32 * (1.0 - amount.clamp(0.0, 1.0))
    }
    pub fn punch_amount_at(&self, index: usize, py: i32) -> f32 {
        let track = self.punch_pad_track(index);
        let t = (py as f32 + 0.5 - track.y as f32) / track.h.max(1) as f32;
        (1.0 - t).clamp(0.0, 1.0)
    }
    pub(super) fn hit_fx(&self, px: i32, py: i32) -> Hit {
        if self.punch_lock().contains(px, py) {
            return Hit::PunchLock;
        }
        if self.punch_source().contains(px, py) {
            return Hit::PunchSource;
        }
        if self.punch_pads().contains(px, py) {
            return Hit::PunchPads;
        }
        if self.punch_set().contains(px, py) {
            return Hit::PunchSet;
        }
        if self.punch_clear().contains(px, py) {
            return Hit::PunchClear;
        }
        for index in 0..Self::PUNCH_PAD_COUNT {
            if self.punch_pad_cell(index).contains(px, py) {
                return Hit::PunchPad(index);
            }
        }
        Hit::None
    }
    pub(super) fn hit_effects(&self, px: i32, py: i32) -> Hit {
        if self.settings_fx_target.contains(px, py) {
            return Hit::FxTarget;
        }
        if self.settings_fx_voice_scope.contains(px, py) {
            return Hit::FxVoiceScope;
        }
        for index in 0..Self::FX_INSERT_COUNT {
            if self.effects_edit_btn(index).contains(px, py) {
                return Hit::EffectEdit(index);
            }
        }
        for index in 0..Self::FX_SLIDER_COUNT {
            if self.settings_fx_slider(index).contains(px, py) {
                return Hit::FxSlider(index);
            }
        }
        Hit::None
    }
    pub fn hit_effects_edit(&self, px: i32, py: i32, param_count: usize) -> Hit {
        if self.effects_edit_close().contains(px, py) {
            return Hit::EffectEditClose;
        }
        for index in 0..param_count.min(6) {
            if self.effects_detail_slider(index).contains(px, py) {
                return Hit::EffectDetailSlider(index);
            }
        }
        Hit::None
    }
    pub fn hit_fx_settings(&self, px: i32, py: i32) -> Hit {
        if self.punch_prio().contains(px, py) {
            return Hit::PunchPrio;
        }
        if self.punch_rpt_mode().contains(px, py) {
            return Hit::PunchRptMode;
        }
        if self.punch_grid_mode().contains(px, py) {
            return Hit::PunchGrid;
        }
        if self.punch_aftertouch().contains(px, py) {
            return Hit::PunchAftertouch;
        }
        if self.punch_dry().contains(px, py) {
            return Hit::PunchDry;
        }
        if self.punch_settings_close().contains(px, py) || self.punch_set().contains(px, py) {
            return Hit::PunchSet;
        }
        Hit::None
    }
    pub fn mix_bus_slider(&self, index: usize) -> Rect {
        let i = (index % Self::MIX_BUS_COUNT) as i32;
        let w = 48;
        let gap = 6;
        Rect {
            x: self.content.x + 8 + i * (w + gap),
            y: self.content.y + 44,
            w,
            h: self.content.h - 60,
        }
    }
    pub fn mix_pad_cell(&self, index: usize) -> Rect {
        let i = (index % 16) as i32;
        let col = i % 4;
        let row = i / 4;
        // Six bus faders (~54px each) sit left of the pad grid.
        let left = self.content.x + 340;
        let top = self.content.y + 44;
        let area_w = self.content.x + self.content.w - 12 - left;
        let area_h = self.content.h - 60;
        let cw = area_w / 4;
        let rh = area_h / 4;
        Rect {
            x: left + col * cw + 4,
            y: top + row * rh + 4,
            w: cw - 8,
            h: rh - 8,
        }
    }
    pub(super) fn hit_mix(&self, px: i32, py: i32) -> Hit {
        for index in 0..Self::MIX_BUS_COUNT {
            if self.mix_bus_slider(index).contains(px, py) {
                return Hit::MixBus(index);
            }
        }
        for index in 0..16 {
            if self.mix_pad_cell(index).contains(px, py) {
                return Hit::MixPad(index);
            }
        }
        Hit::None
    }
    pub fn env_plot(&self) -> Rect {
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 40,
            w: self.content.w - 32,
            h: 168,
        }
    }
    pub fn env_slider(&self, index: usize) -> Rect {
        let i = (index % Self::ENV_SLIDER_COUNT) as i32;
        let w = 72;
        let gap = 18;
        let total = Self::ENV_SLIDER_COUNT as i32 * w + (Self::ENV_SLIDER_COUNT as i32 - 1) * gap;
        let left = self.content.x + (self.content.w - total) / 2;
        let plot = self.env_plot();
        let top = plot.y + plot.h + 20;
        Rect {
            x: left + i * (w + gap),
            y: top,
            w,
            h: (self.content.y + self.content.h - 12 - top).max(80),
        }
    }
    pub(super) fn hit_env(&self, px: i32, py: i32) -> Hit {
        for index in 0..Self::ENV_SLIDER_COUNT {
            if self.env_slider(index).contains(px, py) {
                return Hit::EnvSlider(index);
            }
        }
        Hit::None
    }
    pub(super) fn hit_log(&self, px: i32, py: i32) -> Hit {
        if self.log_clear.contains(px, py) {
            return Hit::LogClear;
        }
        if self.log_all_off.contains(px, py) {
            return Hit::LogAllOff;
        }
        Hit::None
    }
}
