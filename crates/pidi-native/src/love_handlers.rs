//! First Love touch → engine wiring (separate from FM handlers).

use crate::layout::Layout;
use crate::love_tuning::{equal_temperament, list_love_scl_files, load_love_scl};
use crate::model::{LoveUndo, NativeModel};
use crate::session;
use crate::client::Outbox;

impl NativeModel {
    pub fn seq_melody_engine(&self) -> jambox_core::MelodyEngine {
        if self.melody_love {
            jambox_core::MelodyEngine::Love
        } else if self.melody_fm {
            jambox_core::MelodyEngine::Fm
        } else {
            jambox_core::MelodyEngine::Wavetable
        }
    }

    pub fn love_patch(&self) -> jambox_core::LovePatch {
        jambox_core::LovePatch {
            ops: self.love_ops,
            matrix: self.love_matrix,
        }
    }

    pub fn love_scl_entries(&self) -> &[crate::love_tuning::LoveSclEntry] {
        &self.cached_love_scl
    }

    fn refresh_love_scl_cache(&mut self) {
        self.cached_love_scl = list_love_scl_files();
    }

    pub fn open_love_patches(&mut self) {
        self.love_patches_open = true;
        self.love_patch_scroll = 0;
        self.mark_dirty();
    }

    pub fn open_love_tuning(&mut self) {
        self.refresh_love_scl_cache();
        self.love_tuning_open = true;
        self.love_tuning_scroll = 0;
        self.mark_dirty();
    }

    fn sync_love_sliders_from_op(&mut self) {
        let op = self.love_ops[self.love_selected];
        self.love_params = [op.ratio, op.audio, op.fold, op.env];
    }

    fn apply_love_recipe(&mut self, index: usize) {
        let patch = jambox_core::love_recipe_patch(index);
        self.love_recipe = index % jambox_core::LOVE_RECIPE_COUNT;
        self.love_user_live = false;
        self.love_user_index = None;
        self.love_patch_name = jambox_core::love_recipe(self.love_recipe).label.into();
        self.love_ops = patch.ops;
        self.love_matrix = patch.matrix;
        self.love_selected = 3;
        self.sync_love_sliders_from_op();
    }

    fn remember_love(&mut self) {
        self.love_undo.push(LoveUndo {
            recipe: self.love_recipe,
            user_live: self.love_user_live,
            user_index: self.love_user_index,
            name: self.love_patch_name.clone(),
            ops: self.love_ops,
            matrix: self.love_matrix,
            width: self.love_width,
            mono: self.love_mono,
            glide: self.love_glide,
        });
        if self.love_undo.len() > 24 {
            self.love_undo.remove(0);
        }
    }

    pub fn select_love_recipe(&mut self, index: usize, outbox: &mut Outbox) {
        self.remember_love();
        self.apply_love_recipe(index);
        self.push_love_params(outbox);
        let rec = jambox_core::love_recipe(self.love_recipe);
        self.status_line = rec.hint.into();
        self.mark_dirty();
    }

    fn select_love_op(&mut self, index: usize, outbox: &mut Outbox) {
        self.love_selected = index % jambox_core::LOVE_OP_COUNT;
        self.sync_love_sliders_from_op();
        outbox.synth("love_op", self.love_selected as f32);
        self.status_line = format!("op {}", jambox_core::OP_NAMES[self.love_selected]);
        self.mark_dirty();
    }

    fn love_matrix_padded(&self) -> [[f32; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT] {
        let mut out = [[0.0f32; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT];
        for i in 0..jambox_core::LOVE_OP_COUNT {
            for j in 0..jambox_core::LOVE_OP_COUNT {
                out[i][j] = self.love_matrix[i][j];
            }
        }
        out
    }

    pub fn erase_love_link(&mut self, from: usize, to: usize, outbox: &mut Outbox) {
        let from = from % jambox_core::LOVE_OP_COUNT;
        let to = to % jambox_core::LOVE_OP_COUNT;
        if self.love_matrix[from][to] <= 0.02 {
            return;
        }
        self.remember_love();
        self.love_matrix[from][to] = 0.0;
        self.love_user_live = false;
        self.love_user_index = None;
        self.push_love_params(outbox);
        self.status_line = if from == to {
            format!("erased {} feedback", jambox_core::OP_NAMES[from])
        } else {
            format!(
                "erased {} → {}",
                jambox_core::OP_NAMES[from],
                jambox_core::OP_NAMES[to]
            )
        };
        self.mark_dirty();
    }

    fn connect_love(&mut self, from: usize, to: usize, amount: f32, outbox: &mut Outbox) {
        let from = from % jambox_core::LOVE_OP_COUNT;
        let to = to % jambox_core::LOVE_OP_COUNT;
        if self.love_matrix[from][to] > 0.02 {
            self.erase_love_link(from, to, outbox);
            return;
        }
        self.remember_love();
        let amount = amount.clamp(0.25, 0.95);
        self.love_matrix[from][to] = amount;
        self.love_user_live = false;
        self.love_user_index = None;
        outbox.synth("love_connect", jambox_core::pack_love_link(from, to, amount));
        self.status_line = format!(
            "{} → {} · tap wire to erase",
            jambox_core::OP_NAMES[from],
            jambox_core::OP_NAMES[to]
        );
        self.mark_dirty();
    }

    pub fn clear_love_links(&mut self, outbox: &mut Outbox) {
        self.remember_love();
        self.love_user_live = false;
        self.love_user_index = None;
        self.love_matrix = [[0.0; jambox_core::LOVE_OP_COUNT]; jambox_core::LOVE_OP_COUNT];
        outbox.synth("love_clear", 1.0);
        self.status_line = "links cleared".into();
        self.mark_dirty();
    }

    pub fn undo_love(&mut self, outbox: &mut Outbox) {
        let Some(u) = self.love_undo.pop() else {
            self.status_line = "nothing to undo".into();
            self.mark_dirty();
            return;
        };
        self.love_recipe = u.recipe;
        self.love_user_live = u.user_live;
        self.love_user_index = u.user_index;
        self.love_patch_name = u.name;
        self.love_ops = u.ops;
        self.love_matrix = u.matrix;
        self.love_width = u.width;
        self.love_mono = u.mono;
        self.love_glide = u.glide;
        self.sync_love_sliders_from_op();
        self.push_love_params(outbox);
        self.status_line = "undo".into();
        self.mark_dirty();
    }

    pub fn toggle_love_mono(&mut self, outbox: &mut Outbox) {
        self.love_mono = !self.love_mono;
        outbox.synth("love_mono", if self.love_mono { 1.0 } else { 0.0 });
        self.status_line = if self.love_mono {
            "LOVE MONO on"
        } else {
            "LOVE MONO off"
        }
        .into();
        self.mark_dirty();
    }

    pub fn apply_love_slider(&mut self, index: usize, py: i32, outbox: &mut Outbox) {
        if index >= Layout::FM_SLIDER_COUNT {
            return;
        }
        let track = self.layout.fm_slider(index);
        let Some(value) = Self::vertical_slider_t(track, py) else {
            return;
        };
        self.set_love_slider_unit(index, value, outbox);
    }

    pub fn set_love_slider_unit(&mut self, index: usize, value: f32, outbox: &mut Outbox) {
        if index >= Layout::FM_SLIDER_COUNT {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        if index == 4 {
            self.love_width = value;
            outbox.synth("love_width", value);
            self.status_line = format!("LOVE WIDTH {:.2}", value);
            self.mark_dirty();
            return;
        }
        if index == 5 {
            self.love_glide = value;
            outbox.synth("love_glide", value);
            self.status_line = format!("LOVE GLIDE {:.2}", value);
            self.mark_dirty();
            return;
        }
        self.love_params[index] = value;
        let op = &mut self.love_ops[self.love_selected];
        match index {
            0 => op.ratio = value,
            1 => op.audio = value,
            2 => op.fold = value,
            _ => op.env = value,
        }
        outbox.synth("love_op", self.love_selected as f32);
        let name = ["love_ratio", "love_out", "love_fold", "love_morph"][index];
        outbox.synth(name, value);
        self.status_line = if index == 0 {
            format!("RATIO {}", jambox_core::clang_label(value))
        } else {
            format!("{name} {:.2}", value)
        };
        self.mark_dirty();
    }

    pub fn finish_love_draw(&mut self, from: usize, px: i32, py: i32, outbox: &mut Outbox) {
        const TAP_PX: f32 = 24.0;
        let (sx, sy) = self.layout.love_op_center(from);
        let dist = ((px - sx) as f32).hypot((py - sy) as f32);
        if let Some(to) = self.layout.love_op_hit(px, py) {
            if dist >= TAP_PX {
                if self.love_selected != from {
                    self.select_love_op(from, outbox);
                }
                self.connect_love(from, to, 0.7, outbox);
                return;
            }
        }
        self.select_love_op(from, outbox);
    }

    pub fn love_link_matrix_for_hit(&self) -> [[f32; jambox_core::FM_OP_COUNT]; jambox_core::FM_OP_COUNT] {
        self.love_matrix_padded()
    }

    pub fn load_love_patch_index(&mut self, index: usize, outbox: &mut Outbox) {
        if index < jambox_core::LOVE_RECIPE_COUNT {
            self.select_love_recipe(index, outbox);
            return;
        }
        let user = index - jambox_core::LOVE_RECIPE_COUNT;
        let Some(named) = self.love_patches.get(user).cloned() else {
            return;
        };
        self.remember_love();
        self.apply_love_user_patch(&named.patch);
        self.love_user_live = true;
        self.love_user_index = Some(user);
        self.love_patch_name = named.name;
        self.push_love_params(outbox);
        if !named.patch.scl.is_empty() {
            self.love_tuning.scl = named.patch.scl.clone();
        }
        self.status_line = self.love_patch_name.clone();
        self.mark_dirty();
    }

    fn apply_love_user_patch(&mut self, patch: &session::LoveUserPatch) {
        for (i, op) in patch.ops.iter().enumerate().take(jambox_core::LOVE_OP_COUNT) {
            self.love_ops[i] = *op;
        }
        for i in 0..jambox_core::LOVE_OP_COUNT {
            for j in 0..jambox_core::LOVE_OP_COUNT {
                self.love_matrix[i][j] = patch
                    .matrix
                    .get(i)
                    .and_then(|row| row.get(j))
                    .copied()
                    .unwrap_or(0.0);
            }
        }
        self.love_user_live = true;
        self.sync_love_sliders_from_op();
    }

    pub fn delete_selected_love_patch(&mut self, outbox: &mut Outbox) {
        let Some(index) = self.love_user_index.filter(|&i| i < self.love_patches.len()) else {
            self.status_line = "select a saved patch to delete".into();
            self.mark_dirty();
            return;
        };
        if !self.love_user_live {
            return;
        }
        let name = self.love_patches[index].name.clone();
        self.love_patches.remove(index);
        self.love_user_index = None;
        self.love_user_live = false;
        self.select_love_recipe(0, outbox);
        self.status_line = format!("deleted {name}");
        self.mark_dirty();
    }

    pub fn open_love_name(&mut self) {
        self.love_name_buf = self.love_patch_name.clone();
        self.love_name_open = true;
        self.mark_dirty();
    }

    pub fn commit_love_name(&mut self) {
        let name = clean_love_patch_name(&self.love_name_buf);
        let body = session::LoveUserPatch {
            ops: self.love_ops.to_vec(),
            matrix: self
                .love_matrix
                .iter()
                .map(|row| row.to_vec())
                .collect(),
            scl: self.love_tuning.scl.clone(),
        };
        if let Some(i) = self.love_user_index.filter(|&i| i < self.love_patches.len()) {
            self.love_patches[i].name = name.clone();
            self.love_patches[i].patch = body;
        } else {
            self.love_patches.push(session::LoveNamedPatch {
                name: name.clone(),
                patch: body,
            });
            self.love_user_index = Some(self.love_patches.len() - 1);
        }
        self.love_patch_name = name;
        self.love_user_live = true;
        self.love_name_open = false;
        self.status_line = format!("saved {}", self.love_patch_name);
        self.mark_dirty();
    }

    pub fn type_love_name(&mut self, index: u8) {
        let label = crate::layout::fm_name_key_label(index as usize);
        match label {
            "DEL" => {
                self.love_name_buf.pop();
            }
            "SP" => {
                if !self.love_name_buf.is_empty()
                    && !self.love_name_buf.ends_with(' ')
                    && self.love_name_buf.len() < 12
                {
                    self.love_name_buf.push(' ');
                }
            }
            "" => {}
            other => {
                if self.love_name_buf.len() < 12 {
                    self.love_name_buf.push_str(other);
                }
            }
        }
        self.mark_dirty();
    }

    pub fn load_love_tuning_index(&mut self, index: usize, outbox: &mut Outbox) {
        if index == 0 {
            self.love_tuning = equal_temperament();
        } else if let Some(entry) = self.cached_love_scl.get(index - 1) {
            if let Some(t) = load_love_scl(&entry.path) {
                self.love_tuning = t;
            }
        }
        outbox.love_tuning(&self.love_tuning);
        self.status_line = if self.love_tuning.cents.is_empty() {
            "12-TET".into()
        } else {
            format!("tuning {}", self.love_tuning.scl)
        };
        self.mark_dirty();
    }
}

fn clean_love_patch_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let c = ch.to_ascii_uppercase();
        if c.is_ascii_alphanumeric() || c == ' ' || c == '-' {
            if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
                continue;
            }
            out.push(c);
            if out.len() >= 12 {
                break;
            }
        }
    }
    if out.is_empty() {
        "PATCH".into()
    } else {
        out
    }
}