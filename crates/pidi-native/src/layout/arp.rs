use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn arp_banner(&self) -> Rect {
        Rect {
            x: self.content.x + 8,
            y: self.content.y + 6,
            w: self.content.w - 16,
            h: 40,
        }
    }
    pub fn arp_order(&self, index: usize) -> Rect {
        let n = 6i32;
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y: self.arp_banner().y + self.arp_banner().h + 6,
            w: w - 4,
            h: 40,
        }
    }
    pub fn arp_tool(&self, index: usize) -> Rect {
        let n = 8i32;
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y: self.arp_order(0).y + 46,
            w: w - 4,
            h: 40,
        }
    }
    pub fn arp_step(&self, index: usize, count: usize) -> Rect {
        let n = count.max(1) as i32;
        let y = self.arp_tool(0).y + 50;
        let h = if self.show_on_screen_keys { 72 } else { 110 };
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y,
            w: w - 4,
            h,
        }
    }
    pub fn arp_edit_count(&self) -> usize {
        if self.show_on_screen_keys {
            6
        } else {
            4
        }
    }
    pub fn arp_edit(&self, index: usize) -> Rect {
        let n = self.arp_edit_count() as i32;
        let y = self.arp_step(0, 1).y + self.arp_step(0, 1).h + 6;
        let w = (self.content.w - 16) / n;
        Rect {
            x: self.content.x + 8 + (index as i32).min(n - 1) * w,
            y,
            w: w - 4,
            h: 40,
        }
    }
    pub fn arp_keys(&self) -> Rect {
        let top = self.arp_edit(0).y + self.arp_edit(0).h + 6;
        let bottom = self.content.y + self.content.h - 6;
        Rect {
            x: self.content.x + 8,
            y: top,
            w: self.content.w - 16,
            h: (bottom - top).max(48),
        }
    }
    pub fn arp_keyboard_white_rect(&self, index: usize) -> Rect {
        let keys = self.arp_keys();
        let i = index.min(Self::SYNTH_WHITE_COUNT - 1) as i32;
        let w = keys.w / Self::SYNTH_WHITE_COUNT as i32;
        Rect {
            x: keys.x + i * w + 1,
            y: keys.y + 2,
            w: w - 2,
            h: keys.h - 4,
        }
    }
    pub fn arp_keyboard_black_rect(&self, index: usize) -> Rect {
        let keys = self.arp_keys();
        let w = keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let bw = (w * 3) / 5;
        let bh = (keys.h * 58) / 100;
        let white_idx: i32 = match index {
            0 => 0,
            1 => 1,
            2 => 3,
            3 => 4,
            _ => 5,
        };
        Rect {
            x: keys.x + (white_idx + 1) * w - bw / 2,
            y: keys.y + 2,
            w: bw,
            h: bh,
        }
    }
    pub fn arp_keyboard_note_at(&self, px: i32, py: i32) -> Option<u8> {
        if !self.show_on_screen_keys {
            return None;
        }
        let keys = self.arp_keys();
        if !keys.contains(px, py) {
            return None;
        }
        const BLACKS: [(usize, u8); 5] = [(0, 61), (1, 63), (2, 66), (3, 68), (4, 70)];
        for (i, note) in BLACKS {
            if self.arp_keyboard_black_rect(i).contains(px, py) {
                return Some(note);
            }
        }
        let w = keys.w / Self::SYNTH_WHITE_COUNT as i32;
        let white =
            ((px - keys.x) / w.max(1)).clamp(0, Self::SYNTH_WHITE_COUNT as i32 - 1) as usize;
        const WHITE_NOTES: [u8; 7] = [60, 62, 64, 65, 67, 69, 71];
        Some(WHITE_NOTES[white])
    }
    pub(super) fn hit_arp(&self, px: i32, py: i32) -> Hit {
        for i in 0..6 {
            if self.arp_order(i).contains(px, py) {
                return Hit::ArpOrder(i);
            }
        }
        if self.arp_tool(0).contains(px, py) {
            return Hit::ArpLatch;
        }
        if self.arp_tool(1).contains(px, py) {
            return Hit::ArpFeedOutside;
        }
        if self.arp_tool(2).contains(px, py) {
            return Hit::ArpDivision;
        }
        if self.arp_tool(3).contains(px, py) {
            return Hit::ArpOctDown;
        }
        if self.arp_tool(4).contains(px, py) {
            return Hit::ArpOctUp;
        }
        if self.arp_tool(5).contains(px, py) {
            return Hit::ArpOctUp;
        }
        if self.arp_tool(6).contains(px, py) {
            return Hit::ArpGate;
        }
        if self.arp_tool(7).contains(px, py) {
            return Hit::ArpOut;
        }
        for i in 0..16 {
            if self.arp_step(i, 16).contains(px, py) {
                return Hit::ArpStep(i);
            }
        }
        if self.arp_edit(0).contains(px, py) {
            return Hit::ArpIntervalDown;
        }
        if self.arp_edit(1).contains(px, py) {
            return Hit::ArpIntervalUp;
        }
        if self.arp_edit(2).contains(px, py) {
            return Hit::ArpAdd;
        }
        if self.arp_edit(3).contains(px, py) {
            return Hit::ArpDel;
        }
        if self.show_on_screen_keys {
            if self.arp_edit(4).contains(px, py) {
                return Hit::ArpKeyOctDown;
            }
            if self.arp_edit(5).contains(px, py) {
                return Hit::ArpKeyOctUp;
            }
            if let Some(note) = self.arp_keyboard_note_at(px, py) {
                return Hit::SynthKey { note };
            }
        }
        Hit::None
    }
}
