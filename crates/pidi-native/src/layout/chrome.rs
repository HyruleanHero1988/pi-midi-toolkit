use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn midi_close(&self) -> Rect {
        self.update_close
    }
    pub fn midi_source_row(&self, index: usize) -> Rect {
        let i = (index % 3) as i32;
        Rect {
            x: self.content.x + 16,
            y: self.content.y + 68 + i * 54,
            w: self.content.w - 32,
            h: 48,
        }
    }
    pub fn midi_range_cell(&self, index: usize) -> Rect {
        let row = self.midi_source_row(index);
        let has_range = index % midi_core::MidiSource::ALL.len() < 2;
        Rect {
            x: row.x + row.w - 200 - 164,
            y: row.y + 6,
            w: if has_range { 152 } else { 0 },
            h: row.h - 12,
        }
    }
    pub fn midi_dest_cell(&self, index: usize) -> Rect {
        let i = index % midi_core::MidiDest::ALL.len();
        let col = (i % 4) as i32;
        let row = (i / 4) as i32;
        let top = self.content.y + 240;
        let w = (self.content.w - 32) / 4;
        let h = 44;
        Rect {
            x: self.content.x + 16 + col * w,
            y: top + row * (h + 4),
            w: w - 8,
            h,
        }
    }
    pub fn hit_midi_panel(&self, px: i32, py: i32) -> Hit {
        if self.midi_close().contains(px, py) {
            return Hit::MidiClose;
        }
        for i in 0..midi_core::MidiSource::ALL.len() {
            let range = self.midi_range_cell(i);
            if range.w > 0 && range.contains(px, py) {
                return Hit::MidiRange(i);
            }
            if self.midi_source_row(i).contains(px, py) {
                return Hit::MidiSource(i);
            }
        }
        for i in 0..midi_core::MidiDest::ALL.len() {
            if self.midi_dest_cell(i).contains(px, py) {
                return Hit::MidiDest(i);
            }
        }
        Hit::None
    }
    pub fn hit_update_panel(&self, px: i32, py: i32) -> Hit {
        if self.update_close.contains(px, py) {
            return Hit::UpdateClose;
        }
        if self.update_check.contains(px, py) {
            return Hit::UpdateCheck;
        }
        if self.update_apply.contains(px, py) {
            return Hit::UpdateApply;
        }
        Hit::None
    }
    pub fn wifi_close(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 160 - 12,
            y: self.content.y + 10,
            w: 160,
            h: 48,
        }
    }
    pub fn wifi_status_y(&self) -> i32 {
        self.content.y + 66
    }
    pub fn wifi_row(&self, index: usize) -> Rect {
        let y0 = self.content.y + 96;
        Rect {
            x: self.content.x + 12,
            y: y0 + (index as i32) * 56,
            w: self.content.w - 100,
            h: 52,
        }
    }
    pub fn wifi_scroll_up(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 80,
            y: self.content.y + 96,
            w: 68,
            h: 100,
        }
    }
    pub fn wifi_scroll_down(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 80,
            y: self.content.y + 204,
            w: 68,
            h: 100,
        }
    }
    pub fn wifi_scan_btn(&self) -> Rect {
        let pad = 12;
        let btn_h = 64;
        Rect {
            x: self.content.x + pad,
            y: self.content.y + self.content.h - btn_h - pad,
            w: (self.content.w - pad * 3) / 2,
            h: btn_h,
        }
    }
    pub fn wifi_rejoin_btn(&self) -> Rect {
        let scan = self.wifi_scan_btn();
        Rect {
            x: scan.x + scan.w + 12,
            y: scan.y,
            w: scan.w,
            h: scan.h,
        }
    }
    pub fn hit_wifi_panel(&self, px: i32, py: i32) -> Hit {
        if self.wifi_close().contains(px, py) {
            return Hit::WifiClose;
        }
        if self.wifi_scan_btn().contains(px, py) {
            return Hit::WifiScan;
        }
        if self.wifi_rejoin_btn().contains(px, py) {
            return Hit::WifiRejoin;
        }
        if self.wifi_scroll_up().contains(px, py) {
            return Hit::WifiScrollUp;
        }
        if self.wifi_scroll_down().contains(px, py) {
            return Hit::WifiScrollDown;
        }
        for i in 0..crate::wifi::LIST_VISIBLE {
            if self.wifi_row(i).contains(px, py) {
                return Hit::WifiRow(i);
            }
        }
        Hit::None
    }
    pub fn wifi_kb_cancel(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 140 - 8,
            y: self.content.y + 8,
            w: 140,
            h: 40,
        }
    }
    pub fn wifi_kb_show(&self) -> Rect {
        Rect {
            x: self.content.x + self.content.w - 300,
            y: self.content.y + 56,
            w: 100,
            h: 40,
        }
    }
    pub fn wifi_kb_entry(&self) -> Rect {
        Rect {
            x: self.content.x + 12,
            y: self.content.y + 56,
            w: self.content.w - 330,
            h: 40,
        }
    }
    pub fn wifi_kb_grid_origin(&self) -> (i32, i32, i32, i32) {
        // x, y, key_w, key_h
        let x = self.content.x + 8;
        let y = self.content.y + 108;
        let key_w = (self.content.w - 16) / crate::wifi::KB_COLS;
        let key_h = 52;
        (x, y, key_w, key_h)
    }
    pub fn wifi_kb_key(&self, row: usize, col_start: i32, span: u8) -> Rect {
        let (ox, oy, kw, kh) = self.wifi_kb_grid_origin();
        Rect {
            x: ox + col_start * kw,
            y: oy + (row as i32) * kh,
            w: kw * i32::from(span) - 2,
            h: kh - 2,
        }
    }
    pub fn hit_wifi_keyboard(&self, px: i32, py: i32, sym: bool, shift: bool) -> Hit {
        if self.wifi_kb_cancel().contains(px, py) {
            return Hit::WifiKbCancel;
        }
        if self.wifi_kb_show().contains(px, py) {
            return Hit::WifiKbShow;
        }
        let rows = if sym {
            crate::wifi::keyboard_sym_rows()
        } else {
            crate::wifi::keyboard_abc_rows(shift)
        };
        for (ri, row) in rows.iter().enumerate() {
            let mut col = 0i32;
            for (ci, (_label, action, span)) in row.iter().enumerate() {
                let cell = self.wifi_kb_key(ri, col, *span);
                if *action != "pad" && cell.contains(px, py) {
                    return Hit::WifiKbKey { row: ri, col: ci };
                }
                col += i32::from(*span);
            }
        }
        Hit::None
    }
    pub fn hit_power_menu(&self, px: i32, py: i32) -> Hit {
        if self.power_blank_cycle.contains(px, py) {
            return Hit::PowerBlankCycle;
        }
        if self.power_shutdown.contains(px, py) {
            return Hit::PowerShutdown;
        }
        if self.power_reboot.contains(px, py) {
            return Hit::PowerReboot;
        }
        if self.power_screen_off.contains(px, py) {
            return Hit::PowerScreenOff;
        }
        Hit::None
    }
    pub fn nav_cell(&self, index: usize) -> Rect {
        // Jam tabs on the right of the top chrome.
        self.nav_jam(index)
    }
    pub fn nav_back(&self) -> Rect {
        Rect {
            x: 96,
            y: 6,
            w: 44,
            h: self.nav.h - 12,
        }
    }
    pub fn nav_home(&self) -> Rect {
        Rect {
            x: 146,
            y: 6,
            w: 72,
            h: self.nav.h - 12,
        }
    }
    pub fn nav_power(&self) -> Rect {
        Rect {
            x: 224,
            y: 6,
            w: 72,
            h: self.nav.h - 12,
        }
    }
    pub fn nav_chrome_rec(&self) -> Rect {
        Rect {
            x: 302,
            y: 6,
            w: 92,
            h: self.nav.h - 12,
        }
    }
    pub fn nav_jam(&self, index: usize) -> Rect {
        let n = JAM_MODES.len() as i32;
        let w = if n > 5 { 62 } else { 70 };
        let gap = 4;
        let total = n * w + (n - 1) * gap;
        let x0 = self.nav.w - total - 8;
        Rect {
            x: x0 + (index as i32) * (w + gap),
            y: self.nav.y + 6,
            w,
            h: self.nav.h - 12,
        }
    }
    pub fn settings_picker_done(&self) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + self.content.h - 56,
            w: self.content.w - 16,
            h: 48,
        }
    }
    pub fn settings_picker_grid(&self, item_count: usize) -> crate::scroll::GridScroll {
        crate::scroll::GridScroll {
            cols: 4,
            cell_h: 64,
            item_count,
            viewport: Rect {
                x: self.content.x + 8,
                y: self.content.y + 44,
                w: self.content.w - 16,
                h: self.content.h - 44 - 64,
            },
            top_inset: 0,
        }
    }
    pub fn hit_settings_picker(&self, px: i32, py: i32, item_count: usize) -> Hit {
        if self.settings_picker_done().contains(px, py) {
            return Hit::SettingsPickerDone;
        }
        let grid = self.settings_picker_grid(item_count);
        if grid.viewport.contains(px, py) {
            return Hit::ScrollArea(crate::scroll::ScrollKind::SettingsPicker);
        }
        Hit::SettingsPickerDone
    }
    fn settings_fx_insert_block_h(&self) -> i32 {
        self.settings_fx.h - 8
    }
    pub(super) fn settings_fx_insert_cell(&self, index: usize) -> Rect {
        let index = (index % Self::FX_INSERT_COUNT) as i32;
        let area = self.settings_fx;
        let rows = Self::FX_INSERT_COUNT as i32;
        let block_h = self.settings_fx_insert_block_h();
        let row_h = block_h / rows;
        Rect {
            x: area.x,
            y: area.y + 4 + index * row_h,
            w: area.w,
            h: row_h,
        }
    }
    pub fn settings_fx_slider(&self, index: usize) -> Rect {
        let cell = self.settings_fx_insert_cell(index % Self::FX_INSERT_COUNT);
        Rect {
            x: cell.x,
            y: cell.y + 2,
            w: (cell.w - Self::EFFECTS_EDIT_W - 8).max(40),
            h: (cell.h - 4).max(8),
        }
    }
    pub(super) fn hit_settings(&self, px: i32, py: i32) -> Hit {
        if self.settings_panic.contains(px, py) {
            return Hit::SettingsPanic;
        }
        if self.settings_all_off.contains(px, py) {
            return Hit::SettingsAllOff;
        }
        if self.settings_audio.contains(px, py) {
            return Hit::SettingsAudio;
        }
        if self.settings_audio_in.contains(px, py) {
            return Hit::SettingsAudioIn;
        }
        if self.settings_midi.contains(px, py) {
            return Hit::SettingsMidi;
        }
        if self.settings_full_vel.contains(px, py) {
            return Hit::SettingsFullVel;
        }
        if self.settings_scale.contains(px, py) {
            return Hit::SettingsScale;
        }
        if self.settings_kaoss_y_bend.contains(px, py) {
            return Hit::SettingsKaossYBend;
        }
        if self.settings_kaoss_y_vel.contains(px, py) {
            return Hit::SettingsKaossYVel;
        }
        if self.settings_log.contains(px, py) {
            return Hit::SettingsLog;
        }
        if self.settings_map.contains(px, py) {
            return Hit::SettingsMap;
        }
        if self.settings_probe.contains(px, py) {
            return Hit::SettingsProbe;
        }
        if self.settings_power_warn.contains(px, py) {
            return Hit::SettingsPowerWarn;
        }
        if self.settings_wifi.contains(px, py) {
            return Hit::SettingsWifi;
        }
        if self.settings_wifi_usb.contains(px, py) {
            return Hit::SettingsWifiUsb;
        }
        if self.settings_font.contains(px, py) {
            return Hit::SettingsFont;
        }
        if self.settings_update.contains(px, py) {
            return Hit::SettingsUpdate;
        }
        Hit::None
    }
}
