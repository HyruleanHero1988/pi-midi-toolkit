//! DX7 home mode chrome (msfa engine; separate from draw-mode FM).

use std::path::PathBuf;

use crate::layout::{Hit, Layout, Rect};
use crate::client::Outbox;
use crate::dx7_files;
use jambox_core::Dx7SysexPayload;
use crate::model::NativeModel;
use crate::scene::{self, Scene};
use crate::UiMode;

pub const DX7_SLIDER_COUNT: usize = 6;

pub const OP_SLIDER_LABELS: [&str; DX7_SLIDER_COUNT] =
    ["R1", "L1", "R2", "L2", "OUT", "DET"];
pub const PITCH_SLIDER_LABELS: [&str; DX7_SLIDER_COUNT] =
    ["PR1", "PL1", "PR2", "PL2", "PR3", "PL3"];
pub const LFO_SLIDER_LABELS: [&str; DX7_SLIDER_COUNT] =
    ["RATE", "DLY", "PMD", "AMD", "WAVE", "TRN"];

pub(crate) const SLIDER_FIELDS: [usize; DX7_SLIDER_COUNT] = [
    jambox_core::OP_R1,
    jambox_core::OP_L1,
    jambox_core::OP_R1 + 1,
    jambox_core::OP_L1 + 1,
    jambox_core::OP_OL,
    jambox_core::OP_DET,
];

const PITCH_BYTES: [usize; 6] = [
    jambox_core::VOICE_PR1,
    jambox_core::VOICE_PR1 + 4,
    jambox_core::VOICE_PR1 + 1,
    jambox_core::VOICE_PR1 + 5,
    jambox_core::VOICE_PR1 + 2,
    jambox_core::VOICE_PR1 + 6,
];

const LFO_BYTES: [usize; 6] = [
    jambox_core::VOICE_LFS,
    jambox_core::VOICE_LFS + 1,
    jambox_core::VOICE_LPMS,
    jambox_core::VOICE_LFS + 2,
    jambox_core::VOICE_LFW,
    jambox_core::VOICE_TRNSP,
];

pub fn push_dx7_params(model: &NativeModel, outbox: &mut Outbox) {
    outbox.synth("dx7_factory", model.dx7_factory as f32);
    outbox.synth("dx7_op", model.dx7_selected as f32);
    let view = model.dx7_patch_view();
    let alg = jambox_core::algorithm(view);
    outbox.synth("dx7_algorithm", (alg + 1) as f32);
    outbox.synth("dx7_feedback", jambox_core::feedback(view) as f32);
}

pub fn push_dx7_full_patch(model: &NativeModel, outbox: &mut Outbox) {
    push_dx7_params(model, outbox);
    for i in 0..jambox_core::DX7_PATCH_BYTES.min(155) {
        let val = model.dx7_patch[i];
        outbox.synth("dx7_param", jambox_core::pack_dx7_param(i, val));
    }
}

pub fn slider_labels(page: u8) -> &'static [&'static str; DX7_SLIDER_COUNT] {
    match page {
        1 => &PITCH_SLIDER_LABELS,
        2 => &LFO_SLIDER_LABELS,
        _ => &OP_SLIDER_LABELS,
    }
}

fn patch_byte_for_slider(page: u8, op_selected: usize, slider: usize) -> usize {
    match page {
        1 => PITCH_BYTES[slider],
        2 => LFO_BYTES[slider],
        _ => {
            let base = jambox_core::op_base(op_selected);
            base + SLIDER_FIELDS[slider]
        }
    }
}

pub fn apply_dx7_slider(model: &mut NativeModel, slider: usize, py: i32, outbox: &mut Outbox) {
    let col = model.layout.fm_slider(slider);
    let Some(unit) = NativeModel::vertical_slider_t(col, py) else {
        return;
    };
    let val = (unit * 99.0).round() as u8;
    let page = model.dx7_edit_page;
    let idx = patch_byte_for_slider(page, model.dx7_selected, slider);
    let max = if page == 0 && slider == 5 {
        14
    } else if page == 2 && slider == 5 {
        127
    } else {
        99
    };
    let val = val.min(max);
    if page == 0 {
        model.dx7_sliders[slider] = val;
    }
    model.dx7_patch[idx] = val;
    outbox.synth("dx7_param", jambox_core::pack_dx7_param(idx, val));
    if idx == jambox_core::VOICE_ALG {
        outbox.synth(
            "dx7_algorithm",
            (jambox_core::algorithm(&model.dx7_patch) + 1) as f32,
        );
    }
    if idx == jambox_core::VOICE_FB {
        outbox.synth(
            "dx7_feedback",
            jambox_core::feedback(&model.dx7_patch) as f32,
        );
    }
    model.mark_dirty();
}

pub fn refresh_sliders_from_patch(model: &mut NativeModel) {
    let page = model.dx7_edit_page;
    for i in 0..DX7_SLIDER_COUNT {
        let idx = patch_byte_for_slider(page, model.dx7_selected, i);
        model.dx7_sliders[i] = model.dx7_patch[idx].min(99);
    }
}

pub fn draw_dx7(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    if model.dx7_files_open {
        draw_dx7_files(scene, model);
        return;
    }
    if model.dx7_patches_open {
        draw_dx7_patches(scene, model);
        return;
    }

    scene.fill_rect(layout.fm_patch_button(), 0x076678);
    scene.text_centered(
        layout.fm_patch_button(),
        &format!("PATCH  {}", model.dx7_patch_name),
        0xffffff,
        2,
    );
    let imp = layout.dx7_import_btn();
    scene.fill_rect(imp, 0x458588);
    scene.text_centered(imp, "IMP", 0xffffff, 1);
    let exp = layout.dx7_export_btn();
    scene.fill_rect(exp, 0x689d6a);
    scene.text_centered(exp, "EXP", 0x1d2021, 1);
    scene.fill_rect(layout.fm_save(), 0x689d6a);
    scene.text_centered(layout.fm_save(), "SAVE", 0x1d2021, 2);
    let pg = layout.dx7_page_btn();
    scene.fill_rect(pg, 0x7c6f64);
    let pg_lbl = match model.dx7_edit_page {
        1 => "PITCH",
        2 => "LFO",
        _ => "OP",
    };
    scene.text_centered(pg, pg_lbl, 0xfbf1c7, 1);

    scene.text_scaled(
        layout.content.x + 8,
        layout.content.y + 8,
        "PiDI DX7",
        0x83a598,
        2,
    );

    draw_dx7_graph(scene, model);

    let labels = slider_labels(model.dx7_edit_page);
    for index in 0..DX7_SLIDER_COUNT {
        let col = layout.fm_slider(index);
        let idx = patch_byte_for_slider(model.dx7_edit_page, model.dx7_selected, index);
        let value = model.dx7_patch[idx] as f32 / 99.0;
        let color = if index == 4 { 0xfe8019 } else { 0x458588 };
        scene::draw_column_slider(scene, col, labels[index], value, color, 1);
    }

    let alg = jambox_core::algorithm(model.dx7_patch_view());
    scene.text_centered(
        layout.fm_ratio_readout(),
        &jambox_core::algo_label(alg),
        0xa89984,
        2,
    );
    scene::draw_on_screen_keyboard(scene, &layout, model);
}

fn draw_dx7_files(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    scene.fill_rect(layout.content, 0x1d2021);
    scene.text_scaled(layout.content.x + 8, layout.content.y + 4, "SYX FILES", 0x83a598, 2);
    let grid = layout.dx7_file_grid(model.dx7_file_paths.len());
    for index in grid.visible_range(model.dx7_file_scroll) {
        let cell = grid.cell_rect(index, model.dx7_file_scroll);
        let label = model
            .dx7_file_paths
            .get(index)
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("?");
        scene.fill_rect(cell, 0x282828);
        scene.text_centered(cell, label, 0xfbf1c7, 1);
    }
    scene.fill_rect(layout.fm_patch_done(), 0x458588);
    scene.text_centered(layout.fm_patch_done(), "DONE", 0xffffff, 2);
}

fn draw_dx7_patches(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let n = jambox_core::DX7_FACTORY_COUNT + model.dx7_patches.len();
    let grid = layout.fm_patch_grid(n);
    for index in grid.visible_range(model.dx7_patch_scroll) {
        let cell = grid.cell_rect(index, model.dx7_patch_scroll);
        if index < jambox_core::DX7_FACTORY_COUNT {
            let name = jambox_core::factory_name(index);
            let on = model.dx7_factory == index && !model.dx7_user_live;
            scene.fill_rect(cell, if on { 0x076678 } else { 0x1d2021 });
            scene.text_centered(cell, &name, 0xfbf1c7, 1);
        } else {
            let user = index - jambox_core::DX7_FACTORY_COUNT;
            let name = model
                .dx7_patches
                .get(user)
                .map(|p| p.name.as_str())
                .unwrap_or("?");
            let on = model.dx7_user_live && model.dx7_user_index == Some(user);
            scene.fill_rect(cell, if on { 0x689d6a } else { 0x1d2021 });
            scene.text_centered(cell, name, 0xfbf1c7, 1);
        }
    }
    scene.fill_rect(layout.fm_patch_done(), 0x458588);
    scene.text_centered(layout.fm_patch_done(), "DONE", 0xffffff, 2);
}

fn draw_dx7_graph(scene: &mut Scene, model: &NativeModel) {
    let layout = model.layout;
    let rect = layout.fm_graph();
    scene.fill_rect(rect, 0x121520);
    let alg = jambox_core::algorithm(model.dx7_patch_view());
    let graph = jambox_core::algo_graph(alg);
    let r = Layout::FM_OP_RADIUS as f32;
    for src in 0..jambox_core::DX7_OP_COUNT {
        for dst in 0..jambox_core::DX7_OP_COUNT {
            if graph.links[src][dst] == 0 {
                continue;
            }
            let (x0, y0) = layout.fm_op_center(src);
            let (x1, y1) = layout.fm_op_center(dst);
            scene::stroke_fm_link(
                scene,
                x0 as f32,
                y0 as f32,
                x1 as f32,
                y1 as f32,
                r,
                0.85,
                jambox_core::DX7_OP_COLORS[src],
            );
        }
        if graph.feedback[src] {
            let (cx, cy) = layout.fm_op_center(src);
            scene.stroke_disc(
                cx as f32,
                cy as f32,
                r + 8.0,
                3.0,
                jambox_core::DX7_OP_COLORS[src],
                0x121520,
            );
        }
    }
    for index in 0..jambox_core::DX7_OP_COUNT {
        let (cx, cy) = layout.fm_op_center(index);
        let selected = index == model.dx7_selected;
        let radius = r + if selected { 4.0 } else { 0.0 };
        let color = jambox_core::DX7_OP_COLORS[index];
        if selected {
            scene.fill_disc(cx as f32, cy as f32, radius + 5.0, 0xfbf1c7);
        }
        scene.fill_disc(cx as f32, cy as f32, radius, color);
        let label = jambox_core::DX7_OP_NAMES[index];
        scene.text_centered(
            Rect {
                x: cx - 10,
                y: cy - 8,
                w: 20,
                h: 16,
            },
            label,
            0x1d2021,
            1,
        );
    }
}

pub fn handle_hit(model: &mut NativeModel, hit: Hit, outbox: &mut Outbox) -> bool {
    match hit {
        Hit::Dx7Patches => {
            model.dx7_patches_open = true;
            true
        }
        Hit::Dx7PatchDone => {
            model.dx7_patches_open = false;
            model.dx7_files_open = false;
            true
        }
        Hit::Dx7PatchCell(index) => {
            model.load_dx7_patch_index(index, outbox);
            true
        }
        Hit::Dx7Op(index) => {
            model.dx7_selected = index;
            refresh_sliders_from_patch(model);
            outbox.synth("dx7_op", index as f32);
            true
        }
        Hit::Dx7Slider(index) => {
            model.dx7_slider_drag = Some(index);
            true
        }
        Hit::Dx7Save => {
            model.save_dx7_patch();
            true
        }
        Hit::Dx7Page => {
            model.dx7_edit_page = (model.dx7_edit_page + 1) % 3;
            refresh_sliders_from_patch(model);
            true
        }
        Hit::Dx7Import => {
            model.dx7_file_paths = dx7_files::list_syx_files();
            model.dx7_files_open = true;
            model.dx7_file_scroll = 0;
            true
        }
        Hit::Dx7Export => {
            let patch = model.dx7_patch;
            let name = jambox_core::patch_name(&patch);
            let safe = if name.trim().is_empty() {
                "voice".to_string()
            } else {
                name.replace(' ', "_")
            };
            let path = dx7_files::banks_dir().join(format!("{safe}.syx"));
            let _ = dx7_files::export_voice(&path, &patch);
            let bank_path = dx7_files::banks_dir().join("pi_bank.syx");
            let user: Vec<_> = model
                .dx7_patches
                .iter()
                .map(|p| (p.name.clone(), p.packed.clone()))
                .collect();
            let bank = dx7_files::bank_from_user_patches(&patch, &user);
            let _ = dx7_files::export_bank(&bank_path, &bank);
            model.status_line = format!("exported {safe}.syx");
            true
        }
        Hit::Dx7File(index) => {
            let Some(path) = model.dx7_file_paths.get(index).cloned() else {
                return true;
            };
            match dx7_files::import_syx(&path) {
                    Ok(Dx7SysexPayload::Voice(packed)) => {
                        model.load_dx7_packed(packed, outbox);
                        model.dx7_files_open = false;
                        model.status_line = format!("loaded {}", path.display());
                    }
                    Ok(Dx7SysexPayload::Bank(bank)) => {
                        model.load_dx7_packed(bank[0], outbox);
                        model.dx7_patches.clear();
                        for (i, voice) in bank.iter().enumerate().take(32) {
                            let mut patch = [0u8; jambox_core::DX7_PATCH_BYTES];
                            jambox_core::unpack_128_to_155(voice, &mut patch);
                            let nm = jambox_core::patch_name(&patch);
                            model.dx7_patches.push(crate::session::Dx7NamedPatch {
                                name: if nm.is_empty() {
                                    format!("B{:02}", i + 1)
                                } else {
                                    nm
                                },
                                packed: voice.to_vec(),
                            });
                        }
                        model.dx7_user_live = true;
                        model.dx7_user_index = Some(0);
                        model.dx7_files_open = false;
                        model.status_line = "loaded 32-voice bank".into();
                    }
                    Err(e) => model.status_line = e,
                }
            true
        }
        _ => false,
    }
}

pub fn ui_mode() -> UiMode {
    UiMode::Dx7
}