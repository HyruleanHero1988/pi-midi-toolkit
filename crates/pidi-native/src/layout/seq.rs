use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn seq_drum_cell(&self, index: usize) -> Rect {
        self.kit_pad_cell(index)
    }
    pub fn seq_backbone_grid_page(&self) -> Rect {
        Rect {
            x: 0,
            y: HUD_H,
            w: SCREEN_W,
            h: SCREEN_H - HUD_H,
        }
    }
    pub fn seq_backbone_grid_exit(&self) -> Rect {
        let o = self.seq_backbone_grid_page();
        Rect {
            x: o.w - 132,
            y: o.y + 6,
            w: 124,
            h: 30,
        }
    }
    pub fn seq_backbone_grid_transport(&self) -> Rect {
        let o = self.seq_backbone_grid_page();
        Rect {
            x: o.w - 268,
            y: o.y + 6,
            w: 124,
            h: 30,
        }
    }
    pub fn seq_backbone_grid(&self) -> Rect {
        let o = self.seq_backbone_grid_page();
        const HEADER: i32 = 40;
        Rect {
            x: 6,
            y: o.y + HEADER,
            w: o.w - 12,
            h: o.h - HEADER - 6,
        }
    }
    fn seq_backbone_grid_metrics(&self) -> (Rect, i32, i32, i32, i32) {
        let grid = self.seq_backbone_grid();
        let label_w = 40;
        let header_h = 14;
        let steps = crate::seq::BACKBONE_GRID_STEPS as i32;
        let rows = crate::seq::BACKBONE_GRID_MAX_ROWS as i32;
        let step_w = (grid.w - label_w) / steps;
        let row_h = (grid.h - header_h) / rows;
        (grid, label_w, header_h, step_w, row_h)
    }
    pub fn seq_backbone_grid_cell(&self, step: usize, row: usize) -> Rect {
        let (grid, label_w, header_h, step_w, row_h) = self.seq_backbone_grid_metrics();
        let x0 = grid.x + label_w + step as i32 * step_w;
        let y0 = grid.y + header_h + row as i32 * row_h;
        let x1 = if step + 1 >= crate::seq::BACKBONE_GRID_STEPS {
            grid.x + grid.w
        } else {
            grid.x + label_w + (step as i32 + 1) * step_w
        };
        let y1 = if row + 1 >= crate::seq::BACKBONE_GRID_MAX_ROWS {
            grid.y + grid.h
        } else {
            grid.y + header_h + (row as i32 + 1) * row_h
        };
        Rect {
            x: x0,
            y: y0,
            w: (x1 - x0).max(1),
            h: (y1 - y0).max(1),
        }
    }
    pub fn seq_backbone_grid_step_row_at(&self, px: i32, py: i32) -> Option<(usize, usize)> {
        let (grid, label_w, header_h, step_w, row_h) = self.seq_backbone_grid_metrics();
        if !grid.contains(px, py) || px < grid.x + label_w || py < grid.y + header_h {
            return None;
        }
        let x_in = px - grid.x - label_w;
        let y_in = py - grid.y - header_h;
        let step = (x_in / step_w.max(1)).clamp(0, crate::seq::BACKBONE_GRID_STEPS as i32 - 1) as usize;
        let row = (y_in / row_h.max(1)).clamp(0, crate::seq::BACKBONE_GRID_MAX_ROWS as i32 - 1) as usize;
        Some((step, row))
    }
    pub fn hit_seq_backbone_grid(&self, px: i32, py: i32) -> Option<(usize, usize)> {
        self.seq_backbone_grid_step_row_at(px, py)
    }
    pub fn hit_seq(&self, px: i32, py: i32, grid_offer: bool) -> Hit {
        if self.seq_rec.contains(px, py) {
            return Hit::SeqRec;
        }
        if self.seq_play.contains(px, py) {
            return Hit::SeqPlay;
        }
        if self.seq_keep.contains(px, py) {
            return Hit::SeqKeep;
        }
        if self.seq_drop.contains(px, py) {
            return Hit::SeqDrop;
        }
        if self.seq_undo.contains(px, py) {
            return Hit::SeqUndo;
        }
        if self.seq_len_double.contains(px, py) {
            return Hit::SeqLenDouble;
        }
        if self.seq_len_halve.contains(px, py) {
            return Hit::SeqLenHalve;
        }
        if self.seq_extend.contains(px, py) {
            return Hit::SeqExtend;
        }
        if self.seq_cue.contains(px, py) {
            return Hit::SeqCue;
        }
        if self.seq_stop.contains(px, py) {
            return Hit::SeqStop;
        }
        if self.seq_clear.contains(px, py) {
            return Hit::SeqClear;
        }
        if self.seq_to_pad.contains(px, py) {
            return Hit::SeqToPad;
        }
        if self.seq_all_off.contains(px, py) {
            return Hit::SeqAllOff;
        }
        if self.seq_bpm_up.contains(px, py) {
            return Hit::SeqBpmUp;
        }
        if self.seq_bpm_down.contains(px, py) {
            return Hit::SeqBpmDown;
        }
        if self.seq_qnt.contains(px, py) {
            return Hit::ClipQuantize;
        }
        if grid_offer && self.seq_grid_mode.contains(px, py) {
            return Hit::SeqBackboneGridMode;
        }
        if let Some(seg) = self.hit_seq_rec_source(px, py) {
            return Hit::SeqRecSource(seg);
        }
        Hit::None
    }
    pub fn hit_seq_grid(&self, px: i32, py: i32) -> Hit {
        if self.seq_backbone_grid_exit().contains(px, py) {
            return Hit::SeqBackboneGridMode;
        }
        if self.seq_backbone_grid_transport().contains(px, py) {
            return Hit::SeqPlay;
        }
        if let Some((step, row)) = self.hit_seq_backbone_grid(px, py) {
            return Hit::SeqBackboneGrid { step, model: row };
        }
        Hit::None
    }
    pub fn seq_rec_source_seg(&self, index: usize) -> Rect {
        let gap = 4;
        let n = 3usize;
        let total_gap = gap * (n as i32 - 1);
        let seg_w = ((self.seq_rec_source.w - total_gap) / n as i32).max(40);
        Rect {
            x: self.seq_rec_source.x + index as i32 * (seg_w + gap),
            y: self.seq_rec_source.y,
            w: seg_w,
            h: self.seq_rec_source.h,
        }
    }
    pub(super) fn hit_seq_rec_source(&self, px: i32, py: i32) -> Option<u8> {
        for i in 0..3u8 {
            if self.seq_rec_source_seg(i as usize).contains(px, py) {
                return Some(i);
            }
        }
        None
    }
}
