use super::*;

impl Layout {
    pub fn fm_patch_button(&self) -> Rect {
        Rect {
            x: 12,
            y: self.content.y + 8,
            w: 292,
            h: 44,
        }
    }
    pub(in crate::layout) fn fm_tool(&self, slot: i32, w: i32) -> Rect {
        let gap = 8;
        let mut x = 316;
        let widths = [72, 72, 80, 64, 64, 64];
        for i in 0..slot {
            x += widths[i as usize] + gap;
        }
        Rect {
            x,
            y: self.content.y + 8,
            w,
            h: 44,
        }
    }
    pub fn fm_undo(&self) -> Rect {
        self.fm_tool(0, 72)
    }
    pub fn fm_save(&self) -> Rect {
        self.fm_tool(1, 72)
    }
    pub fn fm_clear(&self) -> Rect {
        self.fm_tool(2, 80)
    }
    pub fn fm_oct_down(&self) -> Rect {
        self.fm_tool(3, 64)
    }
    pub fn fm_oct_up(&self) -> Rect {
        self.fm_tool(4, 64)
    }
    pub fn fm_mono(&self) -> Rect {
        self.fm_tool(5, 64)
    }
    pub fn fm_patch_done(&self) -> Rect {
        let gap = 12;
        let total = self.content.w - 32;
        let del_w = 140;
        Rect {
            x: 16,
            y: self.content.y + self.content.h - 56,
            w: total - del_w - gap,
            h: 48,
        }
    }
    pub fn fm_patch_delete(&self) -> Rect {
        let gap = 12;
        let total = self.content.w - 32;
        let del_w = 140;
        Rect {
            x: 16 + (total - del_w - gap) + gap,
            y: self.content.y + self.content.h - 56,
            w: del_w,
            h: 48,
        }
    }
    pub fn fm_patch_grid(&self, item_count: usize) -> crate::scroll::GridScroll {
        crate::scroll::GridScroll {
            cols: 4,
            cell_h: 64,
            item_count,
            viewport: Rect {
                x: 16,
                y: self.content.y + 44,
                w: self.content.w - 32,
                h: self.content.h - 44 - 64,
            },
            top_inset: 0,
        }
    }
    pub fn fm_name_entry(&self) -> Rect {
        Rect {
            x: 16,
            y: self.content.y + 48,
            w: self.content.w - 32,
            h: 48,
        }
    }
    pub fn fm_name_ok(&self) -> Rect {
        Rect {
            x: 16,
            y: self.content.y + self.content.h - 60,
            w: (self.content.w - 40) / 2,
            h: 48,
        }
    }
    pub fn fm_name_cancel(&self) -> Rect {
        let ok = self.fm_name_ok();
        Rect {
            x: ok.x + ok.w + 8,
            y: ok.y,
            w: ok.w,
            h: ok.h,
        }
    }
    pub fn fm_name_key(&self, index: usize) -> Rect {
        let labels = fm_name_key_labels();
        let mut cursor = 0usize;
        let origin_y = self.content.y + 112;
        let row_h = 62;
        let x0 = 12;
        let width = self.content.w - 24;
        for (row, keys) in labels.iter().enumerate() {
            let n = keys.len() as i32;
            let key_w = width / n;
            for col in 0..keys.len() {
                if cursor == index {
                    return Rect {
                        x: x0 + col as i32 * key_w + 2,
                        y: origin_y + row as i32 * row_h + 2,
                        w: key_w - 4,
                        h: row_h - 6,
                    };
                }
                cursor += 1;
            }
        }
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        }
    }
    pub(in crate::layout) fn fm_expanded_h(&self, y: i32, compact: i32, bottom_pad: i32) -> i32 {
        if self.show_on_screen_keys {
            compact
        } else {
            (self.synth_play_bottom() - y - bottom_pad).max(compact)
        }
    }
    pub fn fm_graph(&self) -> Rect {
        let y = self.content.y + 60;
        Rect {
            x: 12,
            y,
            w: 400,
            h: self.fm_expanded_h(y, 170, 0),
        }
    }
    pub fn fm_op_center(&self, index: usize) -> (i32, i32) {
        let g = self.fm_graph();
        // Six ops in a 3×2 grid: A B C on top, D E F below.
        let col = (index % 3) as i32;
        let row = (index / 3) as i32;
        let x = g.x + g.w * (1 + col * 2) / 6;
        let y = g.y + g.h * (1 + row * 2) / 4;
        (x, y)
    }
    pub fn fm_op_extent(&self) -> f32 {
        let g = self.fm_graph();
        ((g.h / 4).min(g.w / 6) - 1) as f32
    }
    pub fn fm_op_hit(&self, px: i32, py: i32) -> Option<usize> {
        let reach = (Self::FM_OP_RADIUS + 12) as f32;
        let reach2 = reach * reach;
        let mut best = None;
        let mut best_d = reach2;
        for index in 0..jambox_core::FM_OP_COUNT {
            let (cx, cy) = self.fm_op_center(index);
            let dx = (px - cx) as f32;
            let dy = (py - cy) as f32;
            let d = dx * dx + dy * dy;
            if d <= best_d {
                best_d = d;
                best = Some(index);
            }
        }
        best
    }
    pub fn fm_feedback_ring_radius(&self, amount: f32) -> f32 {
        let r = Self::FM_OP_RADIUS as f32;
        (r + 6.0 + amount.clamp(0.0, 1.0) * 10.0).min(self.fm_op_extent())
    }
    pub fn fm_on_feedback_ring(&self, px: i32, py: i32, op: usize, amount: f32) -> bool {
        if amount < 0.04 {
            return false;
        }
        const BAND: f32 = 14.0;
        let (cx, cy) = self.fm_op_center(op);
        let ring = self.fm_feedback_ring_radius(amount);
        let dist = ((px - cx) as f32).hypot((py - cy) as f32);
        // Keep the solid disc body for select/draw; only the outer halo deletes.
        let inner = (Self::FM_OP_RADIUS as f32) + 2.0;
        dist >= inner && (dist - ring).abs() <= BAND
    }
    pub fn fm_scope(&self) -> Rect {
        let y = self.content.y + 60;
        Rect {
            x: 420,
            y,
            w: Self::FM_SCOPE_W,
            h: self.fm_expanded_h(y, 170, 0),
        }
    }
    pub(in crate::layout) fn fm_slider_track(&self, index: usize) -> Rect {
        let n = Self::FM_SLIDER_COUNT as i32;
        let w = Self::FM_SLIDER_AREA_W / n;
        let area_x = Self::FM_SLIDER_AREA_X;
        let y = self.content.y + 78;
        // Room for the clang-ratio label under the tracks when keys are gone.
        let pad = if self.show_on_screen_keys { 0 } else { 22 };
        Rect {
            x: area_x + (index as i32) * w + 2,
            y,
            w: w - 4,
            h: self.fm_expanded_h(y, 132, pad),
        }
    }
    pub fn fm_slider(&self, index: usize) -> Rect {
        self.fm_slider_track(index)
    }
    pub fn fm_slider_label(&self, index: usize) -> Rect {
        let track = self.fm_slider_track(index);
        let label_h = 20.min((track.h / 3).max(16));
        Rect {
            x: track.x,
            y: track.y + 2,
            w: track.w,
            h: label_h,
        }
    }
    pub fn fm_ratio_readout(&self) -> Rect {
        let track = self.fm_slider_track(0);
        Rect {
            x: track.x,
            y: track.y + track.h + 4,
            w: track.w,
            h: 16,
        }
    }
    pub(super) fn hit_fm(&self, px: i32, py: i32) -> Hit {
        if self.fm_patch_button().contains(px, py) {
            return Hit::FmPatches;
        }
        if self.fm_undo().contains(px, py) {
            return Hit::FmUndo;
        }
        if self.fm_save().contains(px, py) {
            return Hit::FmSave;
        }
        if self.fm_clear().contains(px, py) {
            return Hit::FmClear;
        }
        if self.fm_oct_down().contains(px, py) {
            return Hit::SynthOctDown;
        }
        if self.fm_oct_up().contains(px, py) {
            return Hit::SynthOctUp;
        }
        if self.fm_mono().contains(px, py) {
            return Hit::FmMono;
        }
        if let Some(index) = self.fm_op_hit(px, py) {
            return Hit::FmOp(index);
        }
        if self.fm_graph().contains(px, py) {
            return Hit::FmGraphBg;
        }
        for index in 0..Self::FM_SLIDER_COUNT {
            if self.fm_slider(index).contains(px, py) {
                return Hit::FmSlider(index);
            }
        }
        if let Some(note) = self.synth_keyboard_note_at(px, py) {
            return Hit::SynthKey { note };
        }
        if self.fm_scope().contains(px, py) {
            return Hit::ScopeMode;
        }
        Hit::None
    }
    pub fn hit_fm_patches(&self, px: i32, py: i32, item_count: usize, scroll_y: i32) -> Hit {
        if self.fm_patch_done().contains(px, py) {
            return Hit::FmPatchDone;
        }
        if self.fm_patch_delete().contains(px, py) {
            return Hit::FmPatchDelete;
        }
        let grid = self.fm_patch_grid(item_count);
        if grid.viewport.contains(px, py) {
            return Hit::ScrollArea(crate::scroll::ScrollKind::FmPatches);
        }
        let _ = scroll_y;
        Hit::None
    }
    pub fn fm_link_hit(
        &self,
        px: i32,
        py: i32,
        matrix: &[[f32; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT],
    ) -> Option<(usize, usize)> {
        const THRESH: f32 = 18.0;
        let r = Self::FM_OP_RADIUS as f32;
        let mut best: Option<(usize, usize)> = None;
        let mut best_d = THRESH * THRESH;
        for src in 0..jambox_core::FM_OP_COUNT {
            for dst in 0..jambox_core::FM_OP_COUNT {
                let amount = matrix[src][dst];
                if amount < 0.04 {
                    continue;
                }
                let d2 = if src == dst {
                    let (cx, cy) = self.fm_op_center(src);
                    let ring = self.fm_feedback_ring_radius(amount);
                    let dx = px as f32 - cx as f32;
                    let dy = py as f32 - cy as f32;
                    let dist = dx.hypot(dy);
                    // Prefer the outer halo — ignore taps on the solid disc body.
                    let inner = r + 2.0;
                    if dist < inner {
                        f32::MAX
                    } else {
                        let gap = (dist - ring).abs();
                        gap * gap
                    }
                } else {
                    let (x0, y0) = self.fm_op_center(src);
                    let (x1, y1) = self.fm_op_center(dst);
                    Self::fm_link_min_dist2(
                        px as f32, py as f32, x0 as f32, y0 as f32, x1 as f32, y1 as f32, r,
                    )
                };
                if d2 < best_d {
                    best_d = d2;
                    best = Some((src, dst));
                }
            }
        }
        best
    }
    pub(in crate::layout) fn fm_link_min_dist2(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> f32 {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len = dx.hypot(dy).max(1.0);
        let ux = dx / len;
        let uy = dy / len;
        let sx = x0 + ux * (radius + 2.0);
        let sy = y0 + uy * (radius + 2.0);
        let ex = x1 - ux * (radius + 4.0);
        let ey = y1 - uy * (radius + 4.0);
        let mx = (sx + ex) * 0.5 - uy * 28.0;
        let my = (sy + ey) * 0.5 + ux * 28.0;
        let steps = ((len * 0.7) as i32).clamp(12, 48);
        let mut best = f32::MAX;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let x = u * u * sx + 2.0 * u * t * mx + t * t * ex;
            let y = u * u * sy + 2.0 * u * t * my + t * t * ey;
            let ddx = px - x;
            let ddy = py - y;
            best = best.min(ddx * ddx + ddy * ddy);
        }
        best
    }
    pub fn hit_fm_name(&self, px: i32, py: i32) -> Hit {
        if self.fm_name_ok().contains(px, py) {
            return Hit::FmNameOk;
        }
        if self.fm_name_cancel().contains(px, py) {
            return Hit::FmNameCancel;
        }
        for index in 0..fm_name_key_count() {
            if self.fm_name_key(index).contains(px, py) {
                return Hit::FmNameKey(index as u8);
            }
        }
        Hit::None
    }
}
