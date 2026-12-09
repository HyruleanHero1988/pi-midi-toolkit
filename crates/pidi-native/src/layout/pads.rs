use super::*;
use crate::mode::UiMode;

impl Layout {
    pub fn phrase_cell(&self, index: usize) -> Rect {
        let col = (index % 4) as i32;
        let row = (index / 4) as i32;
        let gw = self.phrase_grid.w / 4;
        let gh = self.phrase_grid.h / 4;
        Rect {
            x: self.phrase_grid.x + col * gw + 3,
            y: self.phrase_grid.y + row * gh + 3,
            w: gw - 6,
            h: gh - 6,
        }
    }
    pub(super) fn hit_pads(&self, px: i32, py: i32) -> Hit {
        if self.pads_play.contains(px, py) {
            return Hit::PadsPlayView;
        }
        if self.pads_edit.contains(px, py) {
            return Hit::PadsEditView;
        }
        if self.pads_clear.w > 0 && self.pads_clear.contains(px, py) {
            return Hit::PadsClearArm;
        }
        if self.pads_trig.w > 0 && self.pads_trig.contains(px, py) {
            return Hit::PadsTrig;
        }
        if self.pads_mode.w > 0 && self.pads_mode.contains(px, py) {
            return Hit::PadsModeArm;
        }
        if self.pads_rec.w > 0 && self.pads_rec.contains(px, py) {
            return Hit::PadsRec;
        }
        if self.pads_vol_down.w > 0 && self.pads_vol_down.contains(px, py) {
            return Hit::PadsVolDown;
        }
        if self.pads_vol_up.w > 0 && self.pads_vol_up.contains(px, py) {
            return Hit::PadsVolUp;
        }
        if self.pads_voice.w > 0 && self.pads_voice.contains(px, py) {
            return Hit::PadsVoice;
        }
        if self.pads_name.w > 0 && self.pads_name.contains(px, py) {
            return Hit::PadsName;
        }
        if self.pads_channel.w > 0 && self.pads_channel.contains(px, py) {
            return Hit::PadsChannel;
        }
        if self.pads_synth.w > 0 && self.pads_synth.contains(px, py) {
            return Hit::PadsSynth;
        }
        if self.pads_out.w > 0 && self.pads_out.contains(px, py) {
            return Hit::PadsOut;
        }
        if self.pads_qnt.contains(px, py) {
            return Hit::ClipQuantize;
        }
        if self.stop_all.contains(px, py) {
            return Hit::StopAllClips;
        }
        for index in 0..16 {
            if self.phrase_cell(index).contains(px, py) {
                return Hit::PhrasePad(index);
            }
        }
        Hit::None
    }
}
