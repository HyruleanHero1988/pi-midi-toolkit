use super::*;
use super::library::BrowserView;

pub(crate) fn chrome_status(model: &NativeModel) -> String {
    // Short live readout for the status strip — long hints use status_line in content.
    match model.mode {
        UiMode::Kaoss => {
            if model.kaoss_bpm_open {
                if !model.status_line.is_empty() {
                    return model.status_line.chars().take(18).collect();
                }
                return "TEMPO".into();
            }
            if model.kaoss_settings_open {
                return "SETTINGS".into();
            }
            if model.kaoss_color_picker_open {
                return "PAD COLOR".into();
            }
            format!(
                "{:.0} BPM {}",
                model.bpm,
                kaoss_ui::gate(model.kaoss_gate).label
            )
        }
        UiMode::Seq | UiMode::SeqGrid => format!("{:.0} BPM", model.bpm),
        UiMode::Arp => {
            return if model.status.arp_latched {
                format!(
                    "LATCHED {}",
                    kaoss_ui::midi_note_label(model.status.arp_root)
                )
            } else {
                format!("{:.0} BPM {}", model.bpm, model.arp.order.label())
            };
        }
        UiMode::Chords => {
            let name = model
                .chords_current
                .map(|c| c.name())
                .unwrap_or_else(|| "CHORDS".into());
            if model.seq.is_recording() {
                format!("REC {name}")
            } else if model.pads_recording.is_some() {
                format!("PAD {name}")
            } else {
                name
            }
        }
        UiMode::Presets => format!("SLOT {}", model.preset_selected + 1),
        UiMode::Fm if model.fm_name_open => "NAME".into(),
        UiMode::Fm if model.fm_patches_open => "PATCHES".into(),
        UiMode::Fm => format!(
            "{} · {}",
            model.fm_patch_name,
            jambox_core::OP_NAMES[model.fm_selected]
        ),
        UiMode::Synth if model.synth_vib_open => "VIB".into(),
        UiMode::Drums if model.kit_edit_open => "WAVE".into(),
        UiMode::Drums if model.kit_repeat_open => "REPEAT".into(),
        UiMode::Fx => {
            if model.status_line.is_empty() {
                "FX".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Effects => {
            if let Some(effect) = model.effects_edit {
                let name = NativeModel::FX_INSERT_LABELS
                    .get(effect)
                    .copied()
                    .unwrap_or("FX");
                format!("{name} EDIT")
            } else if model.status_line.is_empty() {
                "EFFECTS".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Mix => {
            if model.status_line.is_empty() {
                "MIX".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Settings => {
            if model.probe && model.status_line.is_empty() {
                "PROBE ON".into()
            } else if model.status_line.is_empty() {
                "SETTINGS".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        UiMode::Map => {
            if let Some(ch) = model.map_out_edit {
                format!("CH {} →", ch + 1)
            } else {
                "MAP".into()
            }
        }
        UiMode::Wave => {
            if model.wave_setup {
                format!("SPLIT {:.0} HZ", model.wave_sub_hz)
            } else {
                "WAVE".into()
            }
        }
        UiMode::Ports => {
            if model.status_line.is_empty() {
                "PORTS".into()
            } else {
                model.status_line.chars().take(24).collect()
            }
        }
        _ => {
            if !model.status_line.is_empty() && model.status_line.chars().count() <= 18 {
                model.status_line.clone()
            } else {
                String::new()
            }
        }
    }
}
pub(crate) fn draw_scroll_wave_grid(
    scene: &mut Scene,
    layout: &Layout,
    model: &NativeModel,
    scroll_y: i32,
    morph_a: u16,
    morph_b: u16,
    current_voice: Option<u16>,
) {
    let n = model.wave_names.len();
    let grid = layout.synth_voice_grid(n);
    scene.fill_rect(grid.viewport, 0x141418);
    for index in grid.visible_range(scroll_y) {
        let cell = grid.cell_rect(index, scroll_y);
        if cell.y + cell.h < grid.viewport.y || cell.y > grid.viewport.y + grid.viewport.h {
            continue;
        }
        let color = if Some(index as u16) == current_voice {
            0x689d6a
        } else if index as u16 == morph_a {
            0xb16286
        } else if index as u16 == morph_b {
            0x458588
        } else {
            0x3c3836
        };
        scene.fill_rect(cell, color);
        let label = waves::short_label(&model.wave_names[index]);
        scene.text(cell.x + 10, cell.y + cell.h / 2 - 3, &label, 0xffffff);
    }
}
pub(crate) fn draw_horizontal_labeled_slider(
    scene: &mut Scene,
    track: Rect,
    label: &str,
    value: f32,
    fill_color: u32,
) {
    scene.fill_rect(track, 0x20202c);
    scene.text_scaled(track.x, track.y - 16, label, 0xc0c0d0, 2);
    let v_pad = if track.h < 12 { 1 } else { 4 };
    let fill_h = (track.h - v_pad * 2).max(2);
    let fill_w = (track.w as f32 * value.clamp(0.0, 1.0)) as i32;
    scene.fill_rect(
        Rect {
            x: track.x,
            y: track.y + v_pad,
            w: fill_w.max(2),
            h: fill_h,
        },
        fill_color,
    );
}
pub(crate) fn draw_row_slider(
    scene: &mut Scene,
    row: Rect,
    label: &str,
    value: f32,
    fill_color: u32,
    bipolar_mid: Option<f32>,
) {
    fill_row_slider(scene, row, value, fill_color, bipolar_mid);
    scene.text_centered(row, label, 0xe8e8f0, 2);
}
pub(crate) fn draw_value_row_slider(
    scene: &mut Scene,
    row: Rect,
    label: &str,
    readout: &str,
    value: f32,
    fill_color: u32,
    bipolar_mid: Option<f32>,
) {
    fill_row_slider(scene, row, value, fill_color, bipolar_mid);
    let pad = 10;
    let half = (row.w - pad * 3) / 2;
    let label_rect = Rect {
        x: row.x + pad,
        y: row.y,
        w: half.max(1),
        h: row.h,
    };
    let readout_rect = Rect {
        x: row.x + row.w - pad - half,
        y: row.y,
        w: half.max(1),
        h: row.h,
    };
    scene.text_cell(label_rect, label, 0xe8e8f0, 2, TextAlign::Left);
    scene.text_cell(readout_rect, readout, 0xfbf1c7, 2, TextAlign::Right);
}
pub(crate) fn fill_row_slider(
    scene: &mut Scene,
    row: Rect,
    value: f32,
    fill_color: u32,
    bipolar_mid: Option<f32>,
) {
    scene.fill_rect(row, 0x20202c);
    let inset = 2i32.max((row.h / 10).min(4));
    let inner = Rect {
        x: row.x + inset,
        y: row.y + inset,
        w: row.w - inset * 2,
        h: row.h - inset * 2,
    };
    if let Some(mid) = bipolar_mid {
        let centre = inner.x + (inner.w as f32 * mid.clamp(0.0, 1.0)) as i32;
        scene.fill_rect(
            Rect {
                x: centre - 1,
                y: inner.y,
                w: 2,
                h: inner.h,
            },
            0x707080,
        );
        let travel = ((value - mid).abs() * inner.w as f32) as i32;
        let fill = if value >= mid {
            Rect {
                x: centre,
                y: inner.y,
                w: travel.max(2),
                h: inner.h,
            }
        } else {
            Rect {
                x: centre - travel,
                y: inner.y,
                w: travel.max(2),
                h: inner.h,
            }
        };
        scene.fill_rect(fill, fill_color);
    } else {
        let fill_w = (inner.w as f32 * value.clamp(0.0, 1.0)) as i32;
        scene.fill_rect(
            Rect {
                x: inner.x,
                y: inner.y,
                w: fill_w.max(2),
                h: inner.h,
            },
            fill_color,
        );
    }
}
pub(crate) fn draw_column_slider(
    scene: &mut Scene,
    col: Rect,
    label: &str,
    value: f32,
    fill_color: u32,
    label_scale: i32,
) {
    scene.fill_rect(col, 0x20202c);
    let label_h = 20.min((col.h / 3).max(16));
    let label_band = Rect {
        x: col.x,
        y: col.y + 2,
        w: col.w,
        h: label_h,
    };
    let inset = 3i32.max((col.w / 10).min(6));
    let inner = Rect {
        x: col.x + inset,
        y: col.y + inset,
        w: col.w - inset * 2,
        h: col.h - inset * 2,
    };
    let fill_h = (inner.h as f32 * value.clamp(0.0, 1.0)) as i32;
    scene.fill_rect(
        Rect {
            x: inner.x,
            y: inner.y + inner.h - fill_h,
            w: inner.w,
            h: fill_h.max(2),
        },
        fill_color,
    );
    scene.text_centered(label_band, label, 0xe8e8f0, label_scale);
}
pub(crate) fn draw_on_screen_keyboard(scene: &mut Scene, layout: &Layout, model: &NativeModel) {
    if model.hardware_keybed_connected() {
        return;
    }
    for index in 0..Layout::SYNTH_WHITE_COUNT {
        let key = layout.synth_keyboard_white_rect(index);
        scene.fill_rect(key, 0xf2f2ea);
        scene.fill_rect(
            Rect {
                x: key.x,
                y: key.y + key.h - 2,
                w: key.w,
                h: 2,
            },
            0xc0c0b8,
        );
    }
    const BLACK_LABELS: [&str; 5] = ["C#", "D#", "F#", "G#", "A#"];
    for index in 0..5 {
        let key = layout.synth_keyboard_black_rect(index);
        scene.fill_rect(key, 0x1a1a22);
        scene.text_scaled(key.x + 4, key.y + 4, BLACK_LABELS[index], 0xd0d0d8, 1);
    }
}
pub(crate) fn draw_synth_scope(scene: &mut Scene, model: &NativeModel) {
    let rect = model.layout.synth_scope_rect();
    if model.scope_live {
        paint_scope_grid(scene, rect);
        helpers::draw_live_stereo_scope(scene, rect, model, 0xb8bb26);
        return;
    }
    let table = model
        .wave_bank
        .as_ref()
        .map(|bank| bank.morph_table().as_slice())
        .unwrap_or(&[]);
    helpers::draw_cycle_scope(scene, rect, table, 0xb8bb26);
}
pub(crate) fn paint_scope_grid(scene: &mut Scene, rect: Rect) {
    scene.fill_rect(rect, 0x1a1a12);
    for i in 1..4 {
        let y = rect.y + (rect.h * i) / 4;
        scene.fill(rect.x as f32, y as f32, rect.w as f32, 1.0, 0x2a2a18);
    }
}
pub(crate) fn draw_live_scope(scene: &mut Scene, rect: Rect, model: &NativeModel, color: u32) {
    helpers::draw_span_scope(scene, rect, &model.scope_min, &model.scope_max, color);
}
pub(crate) const SCOPE_LEFT: u32 = 0x458588;
pub(crate) const SCOPE_RIGHT: u32 = 0xfe8019;
pub(crate) fn draw_live_stereo_scope(scene: &mut Scene, rect: Rect, model: &NativeModel, fallback: u32) {
    if helpers::draw_dual_wave_traces(scene, rect, &model.wave_left, &model.wave_right) {
        scene.text_scaled(rect.x + 6, rect.y + rect.h - 14, "L/R", 0x83a598, 1);
        return;
    }
    helpers::draw_span_scope(scene, rect, &model.scope_min, &model.scope_max, fallback);
}
pub(crate) fn draw_dual_wave_traces(scene: &mut Scene, rect: Rect, left: &[i16], right: &[i16]) -> bool {
    if !wave_energy(left) && !wave_energy(right) {
        return false;
    }
    scene.stroke(&scope_polyline(rect, left), SCOPE_LEFT, 2.0);
    scene.stroke(&scope_polyline(rect, right), SCOPE_RIGHT, 2.0);
    true
}
pub(crate) fn wave_energy(samples: &[i16]) -> bool {
    samples.iter().any(|s| s.unsigned_abs() > 32)
}
pub(crate) fn scope_polyline(rect: Rect, samples: &[i16]) -> Vec<(f32, f32)> {
    if samples.is_empty() {
        return Vec::new();
    }
    let pad = 2.0;
    let inner_w = (rect.w as f32 - pad * 2.0).max(1.0);
    let mid = rect.y as f32 + rect.h as f32 * 0.5;
    let amp = (rect.h as f32 * 0.42).max(4.0);
    let last = samples.len().saturating_sub(1).max(1) as f32;
    samples
        .iter()
        .enumerate()
        .map(|(i, sample)| {
            let x = rect.x as f32 + pad + i as f32 * inner_w / last;
            let y = mid - (*sample as f32 / 32767.0) * amp;
            (x, y)
        })
        .collect()
}
pub(crate) fn draw_cycle_scope(scene: &mut Scene, rect: Rect, samples: &[f32], color: u32) {
    paint_scope_grid(scene, rect);
    if samples.is_empty() || samples.iter().all(|s| *s == 0.0) {
        scene.text(rect.x + 24, rect.y + rect.h / 2 - 4, "NO WAVE", 0x504945);
        return;
    }
    let mut min = [0i16; SCOPE_COLUMNS];
    let mut max = [0i16; SCOPE_COLUMNS];
    let n = samples.len();
    for col in 0..SCOPE_COLUMNS {
        let a = col * n / SCOPE_COLUMNS;
        let b = ((col + 1) * n / SCOPE_COLUMNS).max(a + 1).min(n);
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        // Include the first sample of the next column (wrapping at the end) so
        // a jump that lands exactly on a column boundary still gets a vertical
        // span. Without it square/saw lose their mid-cycle edge (2048/192
        // puts sample 1024 at the start of column 96) and the wrap edge.
        for k in a..=b {
            let sample = samples[k % n];
            lo = lo.min(sample);
            hi = hi.max(sample);
        }
        min[col] = (lo.clamp(-1.0, 1.0) * 32767.0) as i16;
        max[col] = (hi.clamp(-1.0, 1.0) * 32767.0) as i16;
    }
    helpers::draw_span_scope(scene, rect, &min, &max, color);
}
pub(crate) fn draw_span_scope(scene: &mut Scene, rect: Rect, min: &[i16], max: &[i16], color: u32) {
    let pad = 2i32;
    let inner_w = (rect.w - pad * 2).max(1) as f32;
    let mid = rect.y as f32 + rect.h as f32 * 0.5;
    let amp = (rect.h as f32 * 0.46).max(1.0);
    scene.fill(rect.x as f32 + pad as f32, mid, inner_w, 1.0, 0x2a2a18);
    let cols = SCOPE_COLUMNS.min(min.len()).min(max.len());
    let col_w = (inner_w / cols as f32).max(1.0);
    for i in 0..cols {
        let lo = min[i] as f32 / 32767.0;
        let hi = max[i] as f32 / 32767.0;
        let y_hi = mid - hi * amp;
        let y_lo = mid - lo * amp;
        let h = (y_lo - y_hi).max(1.0);
        let x = rect.x as f32 + pad as f32 + i as f32 * (inner_w / cols as f32);
        scene.fill(x, y_hi, col_w, h, color);
    }
}
pub(crate) fn stroke_scope_seg(scene: &mut Scene, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).max(1.0) as i32;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = x0 + dx * t;
        let y = y0 + dy * t;
        scene.fill(x, y, 2.0, 2.0, color);
    }
}
pub(crate) fn stroke_fm_link(
    scene: &mut Scene,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    amount: f32,
    color: u32,
) {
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
    let mut prev_x = sx;
    let mut prev_y = sy;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * sx + 2.0 * u * t * mx + t * t * ex;
        let y = u * u * sy + 2.0 * u * t * my + t * t * ey;
        let w = 2.0 + amount * 3.0;
        scene.fill(x - w * 0.5, y - w * 0.5, w, w, color);
        stroke_scope_seg(scene, prev_x, prev_y, x, y, color);
        prev_x = x;
        prev_y = y;
    }
    scene.fill(ex - 3.0, ey - 3.0, 7.0, 7.0, color);
}
pub(crate) fn draw_scope_wave(scene: &mut Scene, rect: Rect, samples: &[f32]) {
    scene.fill_rect(rect, 0x1a1a12);
    for i in 1..4 {
        let y = rect.y + (rect.h * i) / 4;
        scene.fill(rect.x as f32, y as f32, rect.w as f32, 1.0, 0x2a2a18);
    }
    if samples.iter().all(|s| *s == 0.0) {
        scene.text(rect.x + 24, rect.y + rect.h / 2 - 4, "NO WAVE", 0x504945);
        return;
    }
    let n = samples.len().max(2);
    let mid_y = rect.y as f32 + rect.h as f32 * 0.5;
    let amp = (rect.h as f32 * 0.42).max(4.0);
    let mut prev_x = rect.x as f32 + 2.0;
    let mut prev_y = mid_y;
    for (i, s) in samples.iter().enumerate() {
        let x = rect.x as f32 + 2.0 + (i as f32) * ((rect.w - 4) as f32) / (n - 1) as f32;
        let y = mid_y - *s * amp;
        if i > 0 {
            stroke_scope_seg(scene, prev_x, prev_y, x, y, 0xb8bb26);
        }
        prev_x = x;
        prev_y = y;
    }
}
pub(crate) fn seq_drum_abbrev(model: DrumModel) -> &'static str {
    match model {
        DrumModel::Kick => "KK",
        DrumModel::Snare => "SN",
        DrumModel::Clap => "CL",
        DrumModel::HatClosed => "HC",
        DrumModel::HatOpen => "HO",
        DrumModel::TomLo => "T1",
        DrumModel::TomMid => "T2",
        DrumModel::Rim => "RM",
        DrumModel::KickTight => "KT",
        DrumModel::Rimshot => "RS",
        DrumModel::Shaker => "SH",
        DrumModel::HatPedal => "HP",
        DrumModel::TomHi => "T3",
        DrumModel::Cowbell => "CB",
        DrumModel::Clave => "CV",
        DrumModel::Ride => "RD",
    }
}
pub(crate) fn library_btn_label(index: usize, lib: &crate::library::LibraryState) -> &'static str {
    match index {
        0 if lib.previewing() => "STOP",
        0 => "PREVIEW",
        1 if lib.copy_cancelling() => "CANCELLING",
        1 if lib.copy_running() => "CANCEL",
        1 => "COPY ALL",
        2 => "SORT",
        3 if lib.ejecting() => "EJECTING",
        3 if lib.eject_armed() => "CANCEL+EJECT",
        3 => "EJECT",
        4 => lib.source_short(),
        5 => "COPY",
        6 => "LOAD RAM",
        7 => {
            if lib.source == crate::library::LibrarySource::Usb {
                "DEL—"
            } else if lib.delete_armed {
                "DEL?"
            } else {
                "DEL"
            }
        }
        _ => "",
    }
}
pub(crate) fn library_btn_disabled(index: usize, lib: &crate::library::LibraryState) -> bool {
    match index {
        1 => lib.copy_cancelling(),
        3 => lib.ejecting() || !pidi_tracks::usb_is_mounted(&lib.usb),
        5 => lib.copy_running() || lib.source != crate::library::LibrarySource::Usb,
        _ => false,
    }
}
pub(crate) fn library_btn_color(index: usize, flash: u8, lib: &crate::library::LibraryState) -> u32 {
    if library_btn_disabled(index, lib) {
        return 0x32302f;
    }
    let base: u32 = match index {
        0 if lib.previewing() => 0xaf3a03,
        0 => 0x3a5040,
        1 if lib.copy_running() => 0xd65d0e,
        1 => 0x689d6a,
        2 => 0x458588,
        3 if lib.eject_armed() => 0xb57614,
        3 => 0x3d4f6a,
        4 => 0x3d4f6a,
        5 => 0x689d6a,
        6 => 0x458588,
        7 => {
            if lib.delete_armed && lib.source == crate::library::LibrarySource::Local {
                0xcc241d
            } else {
                0x9d0006
            }
        }
        _ => 0x282838,
    };
    if flash > 0 {
        base.saturating_add(0x202020)
    } else {
        base
    }
}
pub(crate) fn library_status_color(status: crate::library::RowStatus) -> u32 {
    use crate::library::RowStatus;
    match status {
        RowStatus::InLib => 0x8ec07c,
        RowStatus::Copying(_) => 0xfabd2f,
        RowStatus::Queued => 0xa89984,
        RowStatus::Failed | RowStatus::NoSpace => 0xfb4934,
        RowStatus::None => 0xa89984,
    }
}
pub(crate) fn draw_browser(
    scene: &mut Scene,
    view: &BrowserView,
    cells: impl Fn(usize) -> Vec<(String, u32)>,
    fill: impl Fn(usize, bool) -> u32,
) {
    use crate::browser::{self, Align};
    let b = view.layout;
    scene.fill_rect(b.rect, 0x1c1c28);
    scene.fill_rect(b.top_bar(), 0x24242e);
    if let Some((title, color)) = &view.title {
        text_in(scene, b.title(view.bar_button.is_some()), title, *color, 2);
    }
    if let Some(label) = &view.bar_button {
        let r = b.bar_button();
        scene.fill_rect(r, 0x3d4f6a);
        scene.text_centered(r, label, 0xffffff, 2);
    }
    let rows = b.rows();
    text_right(
        scene,
        b.page_label(),
        &browser::page_label(view.selected, rows, view.len),
        0xd5c4a1,
        2,
    );
    let draw_cell = |scene: &mut Scene, rect: Rect, col: &browser::Column, s: &str, color: u32| {
        match col.align {
            Align::Left => text_in(scene, rect, s, color, 2),
            Align::Right => text_right(scene, rect, s, color, 2),
        }
    };
    let header = b.header();
    for (rect, col) in b.columns(header, view.columns).into_iter().zip(view.columns) {
        draw_cell(scene, rect, col, col.title, 0x928374);
    }
    let start = browser::page_start(view.selected, rows);
    for row in 0..rows {
        let idx = start + row;
        let cell = b.row(row);
        if idx >= view.len {
            scene.fill_rect(cell, 0x14141c);
            if row == 0 && view.len == 0 {
                text_in(scene, cell, view.empty, 0x928374, 2);
            }
            continue;
        }
        let selected = idx == view.selected;
        scene.fill_rect(cell, fill(idx, selected));
        let texts = cells(idx);
        for ((rect, col), (text, color)) in b
            .columns(cell, view.columns)
            .into_iter()
            .zip(view.columns)
            .zip(texts)
        {
            if !text.is_empty() {
                draw_cell(scene, rect, col, &text, color);
            }
        }
    }
    let can_up = view.selected > 0 && view.len > 0;
    let can_down = view.selected + 1 < view.len;
    for (rect, label, live) in [(b.up(), "UP", can_up), (b.down(), "DOWN", can_down)] {
        scene.fill_rect(rect, if live { 0x3d4f6a } else { 0x24242e });
        scene.text_centered(rect, label, if live { 0xffffff } else { 0x665c54 }, 2);
    }
}
pub(crate) fn browser_fill(selected: bool) -> u32 {
    if selected {
        0x458588
    } else {
        0x282838
    }
}
pub(crate) fn lighten(color: u32, amount: u32) -> u32 {
    let ch = |shift: u32| (((color >> shift) & 0xff) + amount).min(0xff) << shift;
    ch(16) | ch(8) | ch(0)
}
pub(crate) fn text_in(scene: &mut Scene, rect: Rect, s: &str, color: u32, scale: i32) {
    scene.text_cell(rect, s, color, scale, TextAlign::Left);
}
pub(crate) fn text_right(scene: &mut Scene, rect: Rect, s: &str, color: u32, scale: i32) {
    scene.text_cell(rect, s, color, scale, TextAlign::Right);
}
pub(crate) fn midi_connected_names(connected: &str) -> Vec<&str> {
    connected
        .split(" | ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}
pub(crate) fn map_port_is_live(connected: &str, name: &str) -> bool {
    midi_connected_names(connected).iter().any(|n| *n == name)
}
pub(crate) fn map_port_button_label(filter: &str, connected: &str, kind: &str) -> String {
    if filter.trim().is_empty() {
        let n = midi_connected_names(connected).len();
        if kind == "IN" {
            return if n > 1 {
                format!("IN: ALL ({n})")
            } else if n == 1 {
                "IN: ALL".into()
            } else {
                "IN: ALL".into()
            };
        }
        if connected.is_empty() {
            return format!("{kind}: AUTO");
        }
    }
    if !connected.is_empty() {
        if let Some(first) = midi_connected_names(connected).first() {
            return format!("{kind}: {}", midi_core::short_port_label(first));
        }
    }
    if filter.trim().is_empty() {
        format!("{kind}: AUTO")
    } else {
        format!("{kind}: {}", midi_core::short_port_label(filter))
    }
}
pub(crate) fn panel_x(layout: Layout) -> i32 {
    layout.content.x + 24
}
pub(crate) fn adsr_curve_norm(attack: f32, decay: f32, sustain: f32, release: f32) -> [(f32, f32); 5] {
    let a = attack.clamp(0.0, 1.0);
    let d = decay.clamp(0.0, 1.0);
    let s = sustain.clamp(0.0, 1.0);
    let r = release.clamp(0.0, 1.0);
    let aw = 0.06 + a * 0.30;
    let dw = 0.06 + d * 0.30;
    let sw = 0.22;
    let rw = 0.06 + r * 0.30;
    let sum = (aw + dw + sw + rw).max(1e-3);
    let (aw, dw, sw, _rw) = (aw / sum, dw / sum, sw / sum, rw / sum);
    let x1 = aw;
    let x2 = x1 + dw;
    let x3 = x2 + sw;
    [
        (0.0, 0.0),
        (x1, 1.0),
        (x2, s),
        (x3, s),
        (1.0, 0.0),
    ]
}
pub(crate) fn draw_adsr_plot(scene: &mut Scene, plot: Rect, values: [f32; 4]) {
    scene.fill_rect(plot, 0x1a1a22);
    // Thin guides — two 1px lines, not a shaded body.
    scene.fill(
        plot.x as f32 + 8.0,
        (plot.y + plot.h - 10) as f32,
        (plot.w - 16) as f32,
        1.0,
        0x3c3836,
    );
    scene.fill(
        plot.x as f32 + 8.0,
        (plot.y + 12) as f32,
        (plot.w - 16) as f32,
        1.0,
        0x3c3836,
    );

    let corners = adsr_curve_norm(values[0], values[1], values[2], values[3]);
    let pad_x = 10.0;
    let pad_y = 14.0;
    let left = plot.x as f32 + pad_x;
    let top = plot.y as f32 + pad_y;
    let width = (plot.w as f32 - pad_x * 2.0).max(1.0);
    let height = (plot.h as f32 - pad_y * 2.0).max(1.0);
    let to_px = |nx: f32, ny: f32| -> (f32, f32) {
        (left + nx * width, top + (1.0 - ny) * height)
    };

    // Outline only: five ADSR corners. No under-curve fill (that used to
    // emit a tall quad per segment every frame and made ENV feel hung on
    // the Pi when load was already high).
    let pts: [(f32, f32); 5] = [
        to_px(corners[0].0, corners[0].1),
        to_px(corners[1].0, corners[1].1),
        to_px(corners[2].0, corners[2].1),
        to_px(corners[3].0, corners[3].1),
        to_px(corners[4].0, corners[4].1),
    ];
    scene.stroke(&pts, 0xd3869b, 3.0);

    const MARK: [u32; 4] = [0x458588, 0xd79921, 0x689d6a, 0xb16286];
    for (i, &(nx, ny)) in corners[1..].iter().enumerate() {
        let (px, py) = to_px(nx, ny);
        scene.fill(px - 3.0, py - 3.0, 6.0, 6.0, MARK[i.min(3)]);
    }
    scene.text_scaled(plot.x + 12, plot.y + 4, "ADSR", 0x928374, 1);
}
